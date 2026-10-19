//! Real Core/Publisher regressions, including partial-save roots and injected I/O faults.
use super::*;

fn project(f: &Fixture) -> db::ProjectId {
    f.session.state.catalog.project_id
}
fn discard(f: &mut Fixture) -> crate::ProjectSessionDiscardResult {
    let request = f.request(ProjectCommand::DiscardAllSessionEdits);
    let p = project(f);
    let cursor = f.session.edit_cursor();
    pollster::block_on(f.session.discard_all_in_session(&request, p, cursor))
}
fn value(session: &Session, principal: &PrincipalContext, asset: AssetId) -> u64 {
    let copy = pollster::block_on(crate::domain_query::read_document(
        session.storage(),
        session.state(),
        principal,
        &session.domain_adapters,
        asset,
    ))
    .unwrap();
    std::str::from_utf8(&copy.bytes).unwrap().parse().unwrap()
}
fn reopen(f: &Fixture) -> Session {
    let mut session = pollster::block_on(Session::open(
        f.storage.clone(),
        ProjectAccessMode::Writable,
        f.session.ids.clone(),
        HistoryLimits::default(),
    ))
    .unwrap();
    session
        .register_domain_adapter(Arc::new(CounterAdapter {
            typed_asset: f.typed,
        }))
        .unwrap();
    session
}
fn status(f: &Fixture) -> crate::ProjectSessionLifecycleStatus {
    f.session
        .query_session_lifecycle(
            &f.principal,
            project(f),
            f.session.revision(),
            f.session.edit_cursor(),
        )
        .unwrap()
}

#[test]
fn lifecycle_status_and_fully_published_discard_noop_preserve_cursor_history_and_head() {
    let mut f = Fixture::new(false, true);
    let head = f.storage.head();
    let cursor = f.session.edit_cursor();
    let history = f.session.history_state();
    let before = status(&f);
    assert!(before.fully_published);
    assert!(!before.unpublished && !before.save_in_flight && !before.publication_uncertain);
    let result = discard(&mut f);
    assert_eq!(result.command.status, ProjectCommandStatus::Validated);
    assert!(result.command.diff.changes.is_empty());
    assert_eq!((result.from, result.to), (cursor, cursor));
    assert_eq!(f.storage.head(), head);
    assert_eq!(f.session.history_state(), history);
    f.edit(f.selected, 9);
    let accepted = status(&f);
    assert!(accepted.unpublished && !accepted.fully_published);
    assert_eq!(accepted.saved_through.seq, 0);
    assert_eq!(accepted.cursor.seq, 1);
    pollster::block_on(f.session.flush_recovery()).unwrap();
    let synced = status(&f);
    assert_eq!(synced.recovery_synced, synced.cursor);
    assert_eq!(synced.saved_through, accepted.saved_through);
    assert!(!synced.fully_published);
    let save = f.request(ProjectCommand::SaveAll);
    let cursor = f.session.edit_cursor();
    let saved = pollster::block_on(f.session.save_all_in_session(&save, cursor));
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    let head = f.storage.head();
    let history = f.session.history_state();
    assert!(history.can_undo);
    let result = discard(&mut f);
    assert_eq!(result.command.status, ProjectCommandStatus::Validated);
    assert_eq!((result.from, result.to), (cursor, cursor));
    assert_eq!(f.storage.head(), head);
    assert_eq!(f.session.history_state(), history);
}

#[test]
fn lifecycle_discard_partial_document_preserves_saved_asset_and_removes_other_author_body_on_cold_reopen()
 {
    let mut f = Fixture::new(true, true);
    f.edit(f.selected, 10);
    f.edit(f.other, 20);
    let cursor = f.session.edit_cursor();
    let save = f.request(ProjectCommand::CommitWorkingCopy {
        asset: f.selected,
        message: "selected only".into(),
    });
    let saved = pollster::block_on(f.session.save_document_in_session(&save, cursor));
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    let saved_revision = f.session.state.catalog.assets[&f.selected].current_revision;
    assert!(f.session.state.working_copies[&f.other].dirty);
    let before = f.session.edit_cursor();
    let result = discard(&mut f);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    assert_eq!(result.from, before);
    assert_ne!(result.to.session, before.session);
    assert_eq!(result.to.seq, 0);
    assert_eq!(result.command.history, Default::default());
    assert_eq!(
        f.session.state.catalog.assets[&f.selected].current_revision,
        saved_revision
    );
    assert_eq!(value(&f.session, &f.principal, f.selected), 10);
    assert_eq!(value(&f.session, &f.principal, f.other), 0);
    assert!(result.command.diff.changes.iter().any(|c| matches!(c, ProjectChange::Semantic { asset, diff, .. } if *asset == f.other && !diff.changes.is_empty())));
    assert!(status(&f).fully_published);
    let opened = reopen(&f);
    assert_eq!(opened.state(), f.session.state());
    assert!(!opened.has_unpublished_edits());
    assert_eq!(value(&opened, &f.principal, f.other), 0);
    assert_eq!(opened.history_state(), Default::default());
}

#[test]
fn lifecycle_discard_partial_settings_removes_retained_author_catalog_and_bodies_without_reverting_saved_settings()
 {
    let mut f = Fixture::new_configured(true, true, true);
    f.edit(f.selected, 10);
    f.edit(f.other, 20);
    let p = project(&f);
    f.accept(ProjectCommand::CreateFolder {
        parent: crate::ProjectEntryRef::Project { id: p },
        name: "Discarded pending folder".into(),
    });
    let mut settings = super::super::super::settings::current_settings(&f.session.state);
    settings.name = "Saved settings survive discard".into();
    let expected_manifest = f
        .session
        .published_state
        .as_ref()
        .unwrap()
        .catalog
        .project_manifest_hash
        .unwrap();
    f.accept(ProjectCommand::UpdateProjectSettings {
        settings,
        expected_manifest,
    });
    let save = f.request(ProjectCommand::SaveSettings);
    let saved = pollster::block_on(
        f.session
            .save_settings_in_session(&save, f.session.edit_cursor()),
    );
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    let author_before = reopen(&f);
    assert!(author_before.has_unpublished_edits());
    assert_eq!(value(&author_before, &f.principal, f.other), 20);
    let result = discard(&mut f);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    assert_eq!(
        f.session.state.catalog.project_name,
        "Saved settings survive discard"
    );
    assert!(
        !f.session
            .state
            .folders
            .contains(&AssetPath::new("Discarded pending folder").unwrap())
    );
    assert!(result.command.diff.changes.iter().any(|c| matches!(
        c,
        ProjectChange::EntryRemoved {
            target: crate::ProjectEntryRef::Folder { .. }
        }
    )));
    for asset in [f.selected, f.other] {
        assert_eq!(value(&f.session, &f.principal, asset), 0);
    }
    let opened = reopen(&f);
    assert_eq!(opened.state(), f.session.state());
    assert!(!opened.has_unpublished_edits());
    let publisher =
        crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(&f.storage));
    let (_, _, refs) = pollster::block_on(publisher.load_state()).unwrap().unwrap();
    let refs: serde_json::Value = serde_json::from_slice(&refs).unwrap();
    assert!(refs.get("retained_author").is_none());
}

#[test]
fn lifecycle_discard_rejects_foreign_project_stale_cursor_revision_readonly_and_current_asset_denial_without_mutation()
 {
    let mut f = Fixture::new(false, true);
    f.edit(f.selected, 8);
    let request = f.request(ProjectCommand::DiscardAllSessionEdits);
    let cursor = f.session.edit_cursor();
    let head = f.storage.head();
    let state = f.session.state.clone();
    let history = f.session.history_state();
    let wrong_project = f.ids.generate();
    let foreign = pollster::block_on(f.session.discard_all_in_session(
        &request,
        wrong_project,
        cursor,
    ));
    assert_eq!(
        foreign.command.diagnostics[0].code,
        ProjectErrorCode::InvalidTarget
    );
    let stale = crate::ProjectEditCursor {
        seq: cursor.seq - 1,
        ..cursor
    };
    let p = project(&f);
    let rejected = pollster::block_on(f.session.discard_all_in_session(&request, p, stale));
    assert_eq!(rejected.command.status, ProjectCommandStatus::Conflict);
    let mut bad = request.clone();
    bad.expected_revision = ProjectRevision::INITIAL;
    let rejected = pollster::block_on(f.session.discard_all_in_session(&bad, p, cursor));
    assert_eq!(rejected.command.status, ProjectCommandStatus::Conflict);
    f.session.access_mode = ProjectAccessMode::ReadOnly;
    let rejected = pollster::block_on(f.session.discard_all_in_session(&request, p, cursor));
    assert_eq!(
        rejected.command.diagnostics[0].code,
        ProjectErrorCode::PermissionDenied
    );
    f.session.access_mode = ProjectAccessMode::Writable;
    f.session
        .state
        .catalog
        .policies
        .insert(PolicyRule::new(
            f.ids.generate(),
            SubjectSelector::Principal(f.principal.principal()),
            "asset.view".parse().unwrap(),
            db::asset_scope(&f.session.state.catalog, f.other).unwrap(),
            Effect::Deny,
        ))
        .unwrap();
    let denied_state = f.session.state.clone();
    let rejected = pollster::block_on(f.session.discard_all_in_session(&request, p, cursor));
    assert_eq!(
        rejected.command.diagnostics[0].code,
        ProjectErrorCode::PermissionDenied
    );
    assert!(rejected.command.diff.changes.is_empty());
    assert_eq!(f.session.state, denied_state);
    assert_eq!(f.session.edit_cursor(), cursor);
    assert_eq!(f.session.history_state(), history);
    assert_eq!(f.storage.head(), head);
    assert_eq!(state.working_copies, f.session.state.working_copies);
    assert_eq!(
        f.session
            .query_session_lifecycle(&f.principal, wrong_project, f.session.revision(), cursor)
            .unwrap_err()
            .code(),
        crate::ProjectSessionErrorCode::InvalidTarget
    );
    assert_eq!(
        f.session
            .query_session_lifecycle(&f.principal, p, f.session.revision(), stale)
            .unwrap_err()
            .code(),
        crate::ProjectSessionErrorCode::RevisionConflict
    );
}

#[test]
fn lifecycle_discard_freeze_releases_author_guard_but_rejects_suffix_writes_and_saves() {
    let mut f = Fixture::new(true, true);
    f.edit(f.selected, 8);
    let request = f.request(ProjectCommand::DiscardAllSessionEdits);
    let cursor = f.session.edit_cursor();
    let p = project(&f);
    let frozen = f
        .session
        .freeze_session_discard(&request, p, cursor)
        .unwrap()
        .unwrap();
    f.storage.arm();
    let writer = f.storage.clone();
    let worker = std::thread::spawn(move || pollster::block_on(frozen.publish(&writer)));
    f.storage.entered();
    assert!(status(&f).save_in_flight);
    assert_eq!(status(&f).cursor, cursor);
    let undo = f.request(ProjectCommand::Undo);
    let rejected = pollster::block_on(f.session.accept_in_session(&ProjectSessionEditRequest {
        command: undo,
        expected: cursor,
    }));
    assert_eq!(rejected.status, crate::ProjectSessionEditStatus::Rejected);
    assert_eq!(f.session.edit_cursor(), cursor);
    let save = f.request(ProjectCommand::SaveAll);
    assert!(f.session.freeze_session_save(&save, cursor).is_err());
    f.storage.release();
    let result = f
        .session
        .complete_session_discard(worker.join().unwrap(), cursor);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    assert!(status(&f).fully_published);
}

#[test]
fn lifecycle_discard_before_publish_failure_preserves_author_and_history_and_reconcile_only_does_not_create_flight()
 {
    let mut f = Fixture::new(true, true);
    f.edit(f.selected, 8);
    let head = f.storage.head();
    let state = f.session.state.clone();
    let history = f.session.history_state();
    let request = f.request(ProjectCommand::DiscardAllSessionEdits);
    let cursor = f.session.edit_cursor();
    let p = project(&f);
    assert!(
        f.session
            .freeze_session_discard_reconciliation(&request, p, cursor)
            .is_err()
    );
    assert!(!f.session.session_save_in_progress());
    let frozen = f
        .session
        .freeze_session_discard(&request, p, cursor)
        .unwrap()
        .unwrap();
    f.storage.0.fail_next_write.store(true, Ordering::SeqCst);
    let completed = pollster::block_on(frozen.publish(&f.storage));
    let result = f.session.complete_session_discard(completed, cursor);
    assert_ne!(result.command.status, ProjectCommandStatus::Applied);
    assert_eq!(result.to, cursor);
    assert_eq!(f.session.state, state);
    assert_eq!(f.session.history_state(), history);
    assert_eq!(f.storage.head(), head);
    assert!(
        f.session
            .freeze_session_discard_reconciliation(&request, p, cursor)
            .is_err()
    );
}

#[test]
fn lifecycle_discard_lost_head_reply_keeps_original_author_until_exact_reconciliation_then_installs_once()
 {
    let mut f = Fixture::new(true, true);
    f.edit(f.selected, 8);
    let state = f.session.state.clone();
    let history = f.session.history_state();
    let request = f.request(ProjectCommand::DiscardAllSessionEdits);
    let cursor = f.session.edit_cursor();
    let p = project(&f);
    let frozen = f
        .session
        .freeze_session_discard(&request, p, cursor)
        .unwrap()
        .unwrap();
    f.storage.0.fail_after_head.store(true, Ordering::SeqCst);
    let completed = pollster::block_on(frozen.publish(&f.storage));
    let result = f.session.complete_session_discard(completed, cursor);
    assert_ne!(result.command.status, ProjectCommandStatus::Applied);
    assert_eq!(result.to, cursor);
    assert_eq!(f.session.state, state);
    assert_eq!(f.session.history_state(), history);
    let uncertain = status(&f);
    assert!(
        uncertain.publication_uncertain
            && uncertain.recovery_required
            && !uncertain.fully_published
    );
    let new_head = f.storage.head();
    let writes = f.storage.0.head_writes.load(Ordering::SeqCst);
    let mut wrong = request.clone();
    wrong.command_id = f.ids.generate();
    assert!(
        f.session
            .freeze_session_discard_reconciliation(&wrong, p, cursor)
            .is_err()
    );
    let frozen = f
        .session
        .freeze_session_discard_reconciliation(&request, p, cursor)
        .unwrap()
        .unwrap();
    let completed = pollster::block_on(frozen.publish(&f.storage));
    let result = f.session.complete_session_discard(completed, cursor);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    assert_ne!(result.to.session, cursor.session);
    assert_eq!(result.to.seq, 0);
    assert_eq!(f.storage.0.head_writes.load(Ordering::SeqCst), writes);
    assert_eq!(f.storage.head(), new_head);
    assert!(status(&f).fully_published);
    let next_cursor = f.session.edit_cursor();
    assert!(
        f.session
            .freeze_session_discard_reconciliation(&request, p, cursor)
            .is_err()
    );
    assert_eq!(f.session.edit_cursor(), next_cursor);
}

#[test]
fn lifecycle_discard_cleanup_failure_leaves_only_stale_recovery_and_never_replays_discarded_edits()
{
    let mut f = Fixture::new(false, true);
    f.edit(f.selected, 8);
    pollster::block_on(f.session.flush_recovery()).unwrap();
    assert!(
        !pollster::block_on(f.session.recovery_candidates())
            .unwrap()
            .is_empty()
    );
    f.storage.0.fail_removes.store(true, Ordering::SeqCst);
    let result = discard(&mut f);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    assert!(!result.command.diagnostics.is_empty());
    let candidates = pollster::block_on(f.session.recovery_candidates()).unwrap();
    assert!(!candidates.is_empty());
    assert!(candidates.iter().all(|c| !c.base_matches_current_head));
    let opened = reopen(&f);
    assert_eq!(value(&opened, &f.principal, f.selected), 0);
    assert!(!opened.has_unpublished_edits());
}

#[test]
fn lifecycle_discard_shared_core_rejects_external_content_manifest_and_corrupt_saved_cas_without_overwriting()
 {
    for failure in ["content", "manifest", "saved-cas"] {
        let mut f = Fixture::new_configured(true, true, true);
        f.edit(f.selected, 8);
        let state = f.session.state.clone();
        let cursor = f.session.edit_cursor();
        let head = f.storage.head();
        let target = match failure {
            "content" => path(&format!(
                "Content/{}",
                f.session.state.catalog.assets[&f.other].path.as_str()
            )),
            "manifest" => path("project.json"),
            "saved-cas" => {
                let revision = f.session.state.catalog.assets[&f.other]
                    .current_revision
                    .unwrap();
                let hash = f.session.state.catalog.revisions[&revision].blobs[0]
                    .blob
                    .hex();
                path(&format!(".cell/objects/{}/{hash}", &hash[..2]))
            }
            _ => unreachable!(),
        };
        let external = b"External bytes remain untouched";
        f.storage
            .0
            .memory
            .write_atomic(&target, external, &Default::default())
            .unwrap();
        let result = discard(&mut f);
        assert_ne!(
            result.command.status,
            ProjectCommandStatus::Applied,
            "{failure}"
        );
        assert!(result.command.diff.changes.is_empty());
        assert_eq!(f.session.state, state);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.storage.head(), head);
        assert_eq!(
            f.storage
                .0
                .memory
                .read(&target, &Default::default())
                .unwrap(),
            external
        );
    }
}

#[test]
fn lifecycle_discard_frozen_initial_for_published_asset_without_saved_revision_survives_reopen() {
    let mut f = Fixture::new_configured(true, true, true);
    let p = project(&f);
    f.accept(ProjectCommand::CreateAsset {
        parent: crate::ProjectEntryRef::Project { id: p },
        name: "published-initial.bin".into(),
        kind: AssetKind::Binary,
    });
    let asset = f
        .session
        .state
        .catalog
        .assets
        .values()
        .find(|a| a.display_name == "published-initial.bin")
        .unwrap()
        .id;
    f.edit(asset, 99);
    f.edit(f.selected, 10);
    let save = f.request(ProjectCommand::CommitWorkingCopy {
        asset: f.selected,
        message: "selected".into(),
    });
    let cursor = f.session.edit_cursor();
    let saved = pollster::block_on(f.session.save_document_in_session(&save, cursor));
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    assert!(
        f.session.state.catalog.assets[&asset]
            .current_revision
            .is_none()
    );
    let result = discard(&mut f);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    let initial = f.session.state.working_copies[&asset].clone();
    assert!(!initial.dirty);
    assert_eq!(initial.bytes.as_slice(), b"0");
    let opened = reopen(&f);
    assert_eq!(opened.state.working_copies[&asset], initial);
    assert!(
        opened.state.catalog.assets[&asset]
            .current_revision
            .is_none()
    );
}

struct ProjectionProbe {
    inner: CounterAdapter,
    nodes: usize,
    reject_saved: bool,
}
impl ProjectDomainAdapter for ProjectionProbe {
    fn domain(&self) -> cell_semantics::SemanticName {
        self.inner.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        self.inner.supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.inner.create_document(asset)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if self.reject_saved && bytes == b"0" {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "saved document no longer satisfies current domain invariants",
            ));
        }
        self.inner.validate_document(bytes)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        self.inner.apply_action(asset, bytes, revision, request)
    }
    fn query_snapshot_with_project(
        &self,
        p: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = self
            .inner
            .query_snapshot_with_project(p, asset, bytes, revision)?;
        let template = snapshot.nodes.remove(0);
        let mut ids = SequenceIdGenerator::new(9_300_000_000);
        for _ in 0..self.nodes {
            let mut node = template.clone();
            node.reference =
                SemanticRef::persistent("test.counter".parse().unwrap(), ids.next_raw());
            snapshot.nodes.push(node);
        }
        Ok(snapshot)
    }
}

#[test]
fn lifecycle_discard_complete_projection_uses_cumulative_node_budget_and_rejects_invalid_saved_domain_before_publish()
 {
    for reject_saved in [false, true] {
        let mut f = Fixture::new(true, true);
        f.edit(f.selected, 8);
        f.edit(f.other, 9);
        f.session
            .configure_domain_adapter(Arc::new(ProjectionProbe {
                inner: CounterAdapter {
                    typed_asset: f.typed,
                },
                nodes: if reject_saved { 1 } else { 26_000 },
                reject_saved,
            }))
            .unwrap();
        let state = f.session.state.clone();
        let cursor = f.session.edit_cursor();
        let head = f.storage.head();
        let history = f.session.history_state();
        let result = discard(&mut f);
        assert_ne!(result.command.status, ProjectCommandStatus::Applied);
        assert_eq!(
            result.command.diagnostics[0].code,
            if reject_saved {
                ProjectErrorCode::InvalidTarget
            } else {
                ProjectErrorCode::BudgetExceeded
            }
        );
        assert!(result.command.diff.changes.is_empty());
        assert_eq!(f.session.state, state);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.storage.head(), head);
    }
}

#[test]
fn lifecycle_discard_new_epoch_rejects_old_opaque_review_and_current_discard_grant_can_be_revoked()
{
    let mut f = Fixture::new(true, true);
    f.edit(f.selected, 8);
    let command = f.request(ProjectCommand::Undo);
    let plan = pollster::block_on(f.session.prepare_session_edit(&ProjectSessionEditRequest {
        command,
        expected: f.session.edit_cursor(),
    }))
    .unwrap();
    let result = discard(&mut f);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    let clean = f.session.state.clone();
    let cursor = f.session.edit_cursor();
    let rejected = pollster::block_on(f.session.apply_prepared_session_edit(plan));
    assert_eq!(rejected.status, crate::ProjectSessionEditStatus::Conflict);
    assert_eq!(f.session.state, clean);
    assert_eq!(f.session.edit_cursor(), cursor);
    f.edit(f.selected, 9);
    let head = f.storage.head();
    f.session
        .state
        .catalog
        .policies
        .insert(PolicyRule::new(
            f.ids.generate(),
            SubjectSelector::Principal(f.principal.principal()),
            "project.session.discard".parse().unwrap(),
            db::project_scope(&f.session.state.catalog).unwrap(),
            Effect::Deny,
        ))
        .unwrap();
    let denied = discard(&mut f);
    assert_eq!(
        denied.command.diagnostics[0].code,
        ProjectErrorCode::PermissionDenied
    );
    assert_eq!(f.storage.head(), head);
    assert_eq!(value(&f.session, &f.principal, f.selected), 9);
}

#[test]
fn lifecycle_discard_post_head_permission_revocation_is_unknown_until_original_authorized_installation()
 {
    let mut f = Fixture::new(true, true);
    f.edit(f.selected, 8);
    let request = f.request(ProjectCommand::DiscardAllSessionEdits);
    let p = project(&f);
    let cursor = f.session.edit_cursor();
    let author = f.session.state.clone();
    let history = f.session.history_state();
    let frozen = f
        .session
        .freeze_session_discard(&request, p, cursor)
        .unwrap()
        .unwrap();
    let completed = pollster::block_on(frozen.publish(&f.storage));
    let published_head = f.storage.head();
    let writes = f.storage.0.head_writes.load(Ordering::SeqCst);
    // Inject a policy change at the exact publish/installation boundary. Public
    // writer/configuration paths are gated; this proves the final check is safe too.
    let deny = f.ids.generate();
    f.session
        .state
        .catalog
        .policies
        .insert(PolicyRule::new(
            deny,
            SubjectSelector::Principal(f.principal.principal()),
            "asset.view".parse().unwrap(),
            db::asset_scope(&f.session.state.catalog, f.selected).unwrap(),
            Effect::Deny,
        ))
        .unwrap();
    let result = f.session.complete_session_discard(completed, cursor);
    assert_ne!(result.command.status, ProjectCommandStatus::Applied);
    assert_eq!(
        result.command.diagnostics[0].code,
        ProjectErrorCode::RecoveryRequired
    );
    assert!(result.command.diff.changes.is_empty());
    assert_eq!(result.to, cursor);
    assert_eq!(f.session.history_state(), history);
    assert!(status(&f).recovery_required);
    assert!(!status(&f).fully_published);
    assert!(f.session.session_save_needs_reconciliation());
    assert_eq!(f.session.state.working_copies, author.working_copies);
    assert!(
        f.session
            .freeze_session_discard_reconciliation(&request, p, cursor)
            .is_err()
    );
    f.session.state.catalog.policies.remove(deny).unwrap();
    let frozen = f
        .session
        .freeze_session_discard_reconciliation(&request, p, cursor)
        .unwrap()
        .unwrap();
    let completed = pollster::block_on(frozen.publish(&f.storage));
    let result = f.session.complete_session_discard(completed, cursor);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    assert_ne!(result.to.session, cursor.session);
    assert!(status(&f).fully_published);
    assert_eq!(f.storage.head(), published_head);
    assert_eq!(f.storage.0.head_writes.load(Ordering::SeqCst), writes);
}

struct SavedRelationProbe {
    inner: CounterAdapter,
    owner: AssetId,
    target: AssetId,
}
impl ProjectDomainAdapter for SavedRelationProbe {
    fn domain(&self) -> cell_semantics::SemanticName {
        self.inner.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        self.inner.supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.inner.create_document(asset)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.inner.validate_document(bytes)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        self.inner.apply_action(asset, bytes, revision, request)
    }
    fn query_snapshot_with_project(
        &self,
        p: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        self.inner
            .query_snapshot_with_project(p, asset, bytes, revision)
    }
    fn validates_relations(&self) -> bool {
        true
    }
    fn validate_relations(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &crate::ProjectDomainDescriptors,
    ) -> Result<crate::ProjectDomainRelationCheck, ProjectCommandError> {
        if asset != self.owner || bytes != b"10" {
            return Ok(crate::ProjectDomainRelationCheck::Complete);
        }
        let Some(target) = descriptors.get_author(self.target) else {
            return Ok(crate::ProjectDomainRelationCheck::RequireAuthor(vec![
                crate::ProjectDomainAssetReference {
                    asset: self.target,
                    expected_kind: Some(AssetKind::Binary),
                    pinned_revision: None,
                },
            ]));
        };
        if target.bytes.as_ref() != b"20" {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "saved owner references an interface present only in target's unsaved author body",
            ));
        }
        Ok(crate::ProjectDomainRelationCheck::Complete)
    }
}

#[test]
fn lifecycle_discard_rejects_partial_saved_owner_reference_to_other_unsaved_interface_instead_of_publishing_it()
 {
    let mut f = Fixture::new(true, true);
    f.edit(f.selected, 10);
    f.edit(f.other, 20);
    f.session
        .configure_domain_adapter(Arc::new(SavedRelationProbe {
            inner: CounterAdapter {
                typed_asset: f.typed,
            },
            owner: f.selected,
            target: f.other,
        }))
        .unwrap();
    let save = f.request(ProjectCommand::CommitWorkingCopy {
        asset: f.selected,
        message: "save dependent owner only".into(),
    });
    let cursor = f.session.edit_cursor();
    let saved = pollster::block_on(f.session.save_document_in_session(&save, cursor));
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    assert!(f.session.state.working_copies[&f.other].dirty);
    let state = f.session.state.clone();
    let head = f.storage.head();
    let history = f.session.history_state();
    let result = discard(&mut f);
    assert_ne!(result.command.status, ProjectCommandStatus::Applied);
    assert_eq!(
        result.command.diagnostics[0].code,
        ProjectErrorCode::InvalidTarget
    );
    assert!(result.command.diff.changes.is_empty());
    assert_eq!(f.session.state, state);
    assert_eq!(f.session.edit_cursor(), cursor);
    assert_eq!(f.session.history_state(), history);
    assert_eq!(f.storage.head(), head);
    assert_eq!(value(&f.session, &f.principal, f.other), 20);
}

#[test]
fn lifecycle_discard_partial_document_dirty_tombstone_has_full_semantic_diff_and_clean_cold_reopen()
{
    let mut f = Fixture::new_configured(true, true, true);
    f.edit(f.other, 20);
    f.accept(ProjectCommand::DeleteEntries {
        targets: vec![crate::ProjectEntryRef::Asset { id: f.other }],
    });
    f.edit(f.selected, 10);
    let save = f.request(ProjectCommand::CommitWorkingCopy {
        asset: f.selected,
        message: "publish owner and retirement metadata".into(),
    });
    let cursor = f.session.edit_cursor();
    let saved = pollster::block_on(f.session.save_document_in_session(&save, cursor));
    assert_eq!(
        saved.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        saved.command.diagnostics
    );
    assert!(!f.session.state.working_copies.values().any(|c| c.dirty));
    assert!(
        f.session
            .state
            .tombstones
            .iter()
            .any(|t| t.working_copies.values().any(|c| c.dirty))
    );
    assert!(!status(&f).fully_published);
    assert!(
        !f.session
            .session_is_fully_published(project(&f), cursor)
            .unwrap()
    );
    assert_eq!(status(&f).saved_through, cursor);
    assert_eq!(status(&f).cursor, cursor);
    let saved_head = f.storage.head();
    let only_archived = f.request(ProjectCommand::SaveAll);
    let not_saved = pollster::block_on(f.session.save_all_in_session(&only_archived, cursor));
    assert_eq!(not_saved.command.status, ProjectCommandStatus::Unsupported);
    assert_eq!(not_saved.saved_through, cursor);
    assert_eq!(f.storage.head(), saved_head);
    let result = discard(&mut f);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    assert!(result.command.diff.changes.iter().any(|c| matches!(c, ProjectChange::Semantic { asset, diff, before_author_revision: Some(1), .. } if *asset == f.other && !diff.changes.is_empty())));
    assert!(result.command.diff.changes.iter().any(|c| matches!(c, ProjectChange::WorkingCopyChanged { asset, dirty: false } if *asset == f.other)));
    assert!(!f.session.state.catalog.assets.contains_key(&f.other));
    assert!(
        f.session
            .state
            .catalog
            .retired_assets
            .contains_key(&f.other)
    );
    assert!(
        f.session
            .state
            .tombstones
            .iter()
            .all(|t| t.working_copies.values().all(|c| !c.dirty))
    );
    assert!(status(&f).fully_published);
    let mut opened = reopen(&f);
    assert_eq!(opened.state(), f.session.state());
    let restored = ProjectCommandRequest {
        command_id: f.ids.generate(),
        expected_revision: opened.revision(),
        principal: f.principal.clone(),
        label: "restore saved archived body".into(),
        merge_key: None,
        dry_run: false,
        command: ProjectCommand::RestoreEntries {
            targets: vec![crate::ProjectEntryRef::Asset { id: f.other }],
        },
    };
    let accepted = pollster::block_on(opened.accept_in_session(&ProjectSessionEditRequest {
        expected: opened.edit_cursor(),
        command: restored,
    }));
    assert_eq!(
        accepted.status,
        crate::ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        accepted.diagnostics
    );
    assert_eq!(value(&opened, &f.principal, f.other), 0);
}

#[test]
fn lifecycle_original_uncertain_reconcile_has_one_atomic_claim_and_dropped_claim_remains_uncertain()
{
    let mut f = Fixture::new(true, true);
    f.edit(f.selected, 8);
    let request = f.request(ProjectCommand::DiscardAllSessionEdits);
    let p = project(&f);
    let cursor = f.session.edit_cursor();
    let frozen = f
        .session
        .freeze_session_discard(&request, p, cursor)
        .unwrap()
        .unwrap();
    f.storage.0.fail_after_head.store(true, Ordering::SeqCst);
    let completed = pollster::block_on(frozen.publish(&f.storage));
    let unknown = f.session.complete_session_discard(completed, cursor);
    assert_eq!(
        unknown.command.diagnostics[0].code,
        ProjectErrorCode::RecoveryRequired
    );
    let before = status(&f);
    assert!(before.publication_uncertain && !before.save_in_flight);
    let claimed = f
        .session
        .freeze_session_discard_reconciliation(&request, p, cursor)
        .unwrap()
        .unwrap();
    let during = status(&f);
    assert!(during.publication_uncertain && during.save_in_flight && !during.fully_published);
    assert!(f.session.session_save_in_progress());
    let duplicate = f
        .session
        .freeze_session_discard_reconciliation(&request, p, cursor);
    assert!(duplicate.is_err());
    drop(claimed);
    let dropped = status(&f);
    assert!(dropped.publication_uncertain && !dropped.save_in_flight);
    let writes = f.storage.0.head_writes.load(Ordering::SeqCst);
    let claimed = f
        .session
        .freeze_session_discard_reconciliation(&request, p, cursor)
        .unwrap()
        .unwrap();
    let completed = pollster::block_on(claimed.publish(&f.storage));
    let result = f.session.complete_session_discard(completed, cursor);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.command.diagnostics
    );
    assert!(status(&f).fully_published);
    assert!(!status(&f).publication_uncertain);
    assert_eq!(f.storage.0.head_writes.load(Ordering::SeqCst), writes);
}

struct LargeReceiptProbe(CounterAdapter);
impl ProjectDomainAdapter for LargeReceiptProbe {
    fn domain(&self) -> cell_semantics::SemanticName {
        self.0.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        self.0.supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.0.create_document(asset)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.0.validate_document(bytes)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<crate::ProjectDomainApplyResult, ProjectCommandError> {
        self.0.apply_action(asset, bytes, revision, request)
    }
    fn query_snapshot_with_project(
        &self,
        p: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        let mut snapshot = self
            .0
            .query_snapshot_with_project(p, asset, bytes, revision)?;
        // Two compatible complete 4 MiB snapshots fit the source/projection
        // budget, while their lossless NodeUpdated receipt exceeds 8 MiB.
        snapshot.nodes[0].label = format!(
            "{}:{}",
            "L".repeat(4 * 1024 * 1024),
            std::str::from_utf8(bytes).unwrap()
        );
        Ok(snapshot)
    }
}

#[test]
fn lifecycle_discard_complete_receipt_budget_rejects_oversized_lossless_diff_before_publication() {
    let mut f = Fixture::new(true, true);
    f.edit(f.selected, 8);
    f.session
        .configure_domain_adapter(Arc::new(LargeReceiptProbe(CounterAdapter {
            typed_asset: f.typed,
        })))
        .unwrap();
    let state = f.session.state.clone();
    let cursor = f.session.edit_cursor();
    let head = f.storage.head();
    let history = f.session.history_state();
    let writes = f.storage.0.head_writes.load(Ordering::SeqCst);
    let result = discard(&mut f);
    assert_eq!(
        result.command.diagnostics[0].code,
        ProjectErrorCode::BudgetExceeded
    );
    assert_ne!(result.command.status, ProjectCommandStatus::Applied);
    assert!(result.command.diff.changes.is_empty());
    assert_eq!(f.session.state, state);
    assert_eq!(f.session.edit_cursor(), cursor);
    assert_eq!(f.session.history_state(), history);
    assert_eq!(f.storage.head(), head);
    assert_eq!(f.storage.0.head_writes.load(Ordering::SeqCst), writes);
    assert!(!f.session.session_save_needs_reconciliation());
}

#[test]
fn lifecycle_discard_requires_current_project_view_even_with_discard_and_asset_grants() {
    let mut f = Fixture::new_configured(true, true, true);
    f.edit(f.selected, 8);
    let mut settings = super::super::super::settings::current_settings(&f.session.state);
    settings.name = "Unpublished private project settings".into();
    let expected_manifest = f
        .session
        .published_state
        .as_ref()
        .unwrap()
        .catalog
        .project_manifest_hash
        .unwrap();
    f.accept(ProjectCommand::UpdateProjectSettings {
        settings,
        expected_manifest,
    });
    f.session
        .state
        .catalog
        .policies
        .insert(PolicyRule::new(
            f.ids.generate(),
            SubjectSelector::Principal(f.principal.principal()),
            "project.view".parse().unwrap(),
            db::project_scope(&f.session.state.catalog).unwrap(),
            Effect::Deny,
        ))
        .unwrap();
    let state = f.session.state.clone();
    let cursor = f.session.edit_cursor();
    let head = f.storage.head();
    let history = f.session.history_state();
    let result = discard(&mut f);
    assert_eq!(
        result.command.diagnostics[0].code,
        ProjectErrorCode::PermissionDenied
    );
    assert!(result.command.diff.changes.is_empty());
    assert_eq!(f.session.state, state);
    assert_eq!(f.session.edit_cursor(), cursor);
    assert_eq!(f.session.history_state(), history);
    assert_eq!(f.storage.head(), head);
    assert!(!f.session.session_save_needs_reconciliation());
    assert_eq!(
        f.session
            .query_session_lifecycle(&f.principal, project(&f), f.session.revision(), cursor)
            .unwrap_err()
            .code(),
        crate::ProjectSessionErrorCode::PermissionDenied
    );
}
