use super::*;
use crate::test_support::CrashStorage;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_storage::{OperationContext, Storage, VirtualPath};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

type Session = ProjectResourceSession<CrashStorage, SequenceIdGenerator>;
async fn fixture(seed: u128) -> (Session, PrincipalContext, SequenceIdGenerator) {
    fixture_with_storage(CrashStorage::default(), seed).await
}
async fn fixture_with_storage<S: AsyncStorage>(
    storage: S,
    seed: u128,
) -> (
    ProjectResourceSession<S, SequenceIdGenerator>,
    PrincipalContext,
    SequenceIdGenerator,
) {
    let mut ids = SequenceIdGenerator::new(seed);
    let principal = PrincipalContext::new(ids.generate());
    let mut catalog = db::ResourceCatalog::new(ids.generate(), "Prepared outcomes");
    for capability in [
        "project.view",
        "project.resource.create",
        "project.resource.rename",
    ] {
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                capability.parse().unwrap(),
                db::project_scope(&catalog).unwrap(),
                Effect::Allow,
            ))
            .unwrap();
    }
    let session = ProjectResourceSession::create(
        storage,
        ProjectResourceState::new(catalog, BTreeMap::new()).unwrap(),
        ProjectAccessMode::Writable,
        ids.clone(),
        HistoryLimits::default(),
    )
    .await
    .unwrap();
    (session, principal, ids)
}
fn request<S: AsyncStorage>(
    session: &ProjectResourceSession<S, SequenceIdGenerator>,
    principal: &PrincipalContext,
    ids: &mut SequenceIdGenerator,
    name: &str,
) -> ProjectCommandRequest {
    ProjectCommandRequest {
        command_id: ids.generate(),
        expected_revision: session.revision(),
        principal: principal.clone(),
        label: "Create reviewed folder".into(),
        merge_key: None,
        dry_run: false,
        command: ProjectCommand::CreateFolder {
            parent: crate::ProjectEntryRef::Project {
                id: session.state.catalog.project_id,
            },
            name: name.into(),
        },
    }
}
fn clone_opaque_for_adversarial_test(
    plan: &crate::PreparedProjectCommand<SequenceIdGenerator>,
) -> crate::PreparedProjectCommand<SequenceIdGenerator> {
    // Public plans intentionally have no Clone/Deserialize; test the internal replay guard too.
    crate::PreparedProjectCommand {
        request: plan.request.clone(),
        outcome_ticket: plan.outcome_ticket.clone(),
        change: plan.change.clone(),
        next_ids: plan.next_ids.clone(),
        head: plan.head.clone(),
        state_epoch: plan.state_epoch,
        adapter_count: plan.adapter_count,
        import: None,
    }
}
fn is_unknown(value: ProjectPreparedCommandOutcome) -> bool {
    matches!(value, ProjectPreparedCommandOutcome::Unknown { .. })
}

#[test]
fn successful_lost_reply_is_metadata_applied_and_repeated_queries_do_not_write_or_reapply() {
    pollster::block_on(async {
        let (mut session, principal, mut ids) = fixture(3_010_000).await;
        let request = request(&session, &principal, &mut ids, "Once");
        let plan = session.prepare_command(&request).await.unwrap();
        let duplicate = clone_opaque_for_adversarial_test(&plan);
        let ticket = plan.outcome_ticket();
        assert_eq!(ticket.command_id(), request.command_id);
        assert!(is_unknown(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap()
        ));
        let before = session.history_state();
        // Actual Core applies; pretend the transport drops this entire response.
        let applied = session.apply_prepared(plan).await;
        assert_eq!(applied.status, ProjectCommandStatus::Applied);
        let applied_revision = applied.revision;
        drop(applied);
        assert_eq!(session.history_state().undo_len, before.undo_len + 1);
        let writes = session.storage.writes.load(Ordering::SeqCst);
        let state = session.state.clone();
        let history = session.history_state();
        for _ in 0..5 {
            assert_eq!(
                session
                    .prepared_command_outcome(&principal, &ticket)
                    .unwrap(),
                ProjectPreparedCommandOutcome::Applied {
                    revision: applied_revision
                }
            );
        }
        let duplicate_result = session.apply_prepared(duplicate).await;
        assert_eq!(duplicate_result.status, ProjectCommandStatus::Rejected);
        assert_eq!(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap(),
            ProjectPreparedCommandOutcome::Applied {
                revision: applied_revision
            }
        );
        assert_eq!(session.state, state);
        assert_eq!(session.history_state(), history);
        assert_eq!(session.storage.writes.load(Ordering::SeqCst), writes);
        assert!(session.prepared_outcomes.metadata_bytes() <= MAX_METADATA_BYTES);
    });
}

#[test]
fn same_command_id_preparations_have_distinct_outcomes_and_unapplied_cancel_stays_unknown() {
    pollster::block_on(async {
        let (mut session, principal, mut ids) = fixture(3_020_000).await;
        let request = request(&session, &principal, &mut ids, "SameId");
        let first = session.prepare_command(&request).await.unwrap();
        let second = session.prepare_command(&request).await.unwrap();
        let cancelled = session.prepare_command(&request).await.unwrap();
        let (first_ticket, second_ticket, cancelled_ticket) = (
            first.outcome_ticket(),
            second.outcome_ticket(),
            cancelled.outcome_ticket(),
        );
        assert_eq!(first_ticket.command_id(), second_ticket.command_id());
        assert!(!first_ticket.same_preparation(&second_ticket));
        drop(cancelled);
        let result = session.apply_prepared(first).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(
            session.apply_prepared(second).await.status,
            ProjectCommandStatus::Conflict
        );
        assert_eq!(
            session
                .prepared_command_outcome(&principal, &first_ticket)
                .unwrap(),
            ProjectPreparedCommandOutcome::Applied {
                revision: result.revision
            }
        );
        assert!(matches!(
            session
                .prepared_command_outcome(&principal, &second_ticket)
                .unwrap(),
            ProjectPreparedCommandOutcome::NotApplied {
                code: Some(ProjectErrorCode::RevisionConflict),
                ..
            }
        ));
        assert!(is_unknown(
            session
                .prepared_command_outcome(&principal, &cancelled_ticket)
                .unwrap()
        ));
    });
}

#[test]
fn owner_is_checked_on_apply_and_query_even_with_the_same_head_epoch_and_principal() {
    pollster::block_on(async {
        let (session, principal, mut ids) = fixture(3_030_000).await;
        let plan = session
            .prepare_command(&request(&session, &principal, &mut ids, "Foreign"))
            .await
            .unwrap();
        let ticket = plan.outcome_ticket();
        let mut other = ProjectResourceSession::open(
            crate::staging::BorrowedStorage(&session.storage),
            ProjectAccessMode::Writable,
            ids.clone(),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        assert_eq!(other.revision(), session.revision());
        assert_eq!(other.state_epoch, session.state_epoch);
        let before = other.state.clone();
        let history = other.history_state();
        let result = other.apply_prepared(plan).await;
        assert_eq!(result.status, ProjectCommandStatus::Rejected);
        assert_eq!(result.diagnostics[0].code, ProjectErrorCode::InvalidTarget);
        assert_eq!(other.state, before);
        assert_eq!(other.history_state(), history);
        assert_eq!(
            other.prepared_command_outcome(&principal, &ticket).unwrap(),
            ProjectPreparedCommandOutcome::Unknown {
                reason: ProjectPreparedOutcomeUnknownReason::ForeignSession
            }
        );
        assert!(is_unknown(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap()
        ));
    });
}

#[test]
fn outcome_query_checks_the_bound_principal_and_current_project_view_permission() {
    pollster::block_on(async {
        let (mut session, principal, mut ids) = fixture(3_040_000).await;
        let plan = session
            .prepare_command(&request(&session, &principal, &mut ids, "Permission"))
            .await
            .unwrap();
        let ticket = plan.outcome_ticket();
        assert_eq!(
            session.apply_prepared(plan).await.status,
            ProjectCommandStatus::Applied
        );
        let other = PrincipalContext::new(ids.generate());
        session
            .state
            .catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(other.principal()),
                "project.view".parse().unwrap(),
                db::project_scope(&session.state.catalog).unwrap(),
                Effect::Allow,
            ))
            .unwrap();
        assert_eq!(
            session
                .prepared_command_outcome(&other, &ticket)
                .unwrap_err()
                .code,
            ProjectErrorCode::PermissionDenied
        );
        session
            .state
            .catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                "project.view".parse().unwrap(),
                db::project_scope(&session.state.catalog).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        assert_eq!(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap_err()
                .code,
            ProjectErrorCode::PermissionDenied
        );
    });
}

#[test]
fn thirty_two_receipts_and_sixty_four_kib_bound_eviction_returns_unknown() {
    pollster::block_on(async {
        let (mut session, principal, mut ids) = fixture(3_050_000).await;
        let mut tickets = Vec::new();
        for index in 0..35 {
            let plan = session
                .prepare_command(&request(
                    &session,
                    &principal,
                    &mut ids,
                    &format!("Folder{index}"),
                ))
                .await
                .unwrap();
            tickets.push(plan.outcome_ticket());
            assert_eq!(
                session.apply_prepared(plan).await.status,
                ProjectCommandStatus::Applied
            );
            assert!(session.prepared_outcomes.receipts.len() <= MAX_RECEIPTS);
            assert!(session.prepared_outcomes.metadata_bytes() <= MAX_METADATA_BYTES);
        }
        assert_eq!(session.prepared_outcomes.receipts.len(), 32);
        for ticket in &tickets[..3] {
            assert_eq!(
                session
                    .prepared_command_outcome(&principal, ticket)
                    .unwrap(),
                ProjectPreparedCommandOutcome::Unknown {
                    reason: ProjectPreparedOutcomeUnknownReason::NotObservedOrExpired
                }
            );
        }
        assert!(matches!(
            session
                .prepared_command_outcome(&principal, tickets.last().unwrap())
                .unwrap(),
            ProjectPreparedCommandOutcome::Applied { .. }
        ));
    });
}

#[test]
fn real_failure_before_publication_is_known_not_applied() {
    pollster::block_on(async {
        let (mut session, principal, mut ids) = fixture(3_060_000).await;
        let plan = session
            .prepare_command(&request(&session, &principal, &mut ids, "NeverPublished"))
            .await
            .unwrap();
        let ticket = plan.outcome_ticket();
        let before = session.state.clone();
        let revision = session.revision();
        let history = session.history_state();
        session.storage.writes.store(0, Ordering::SeqCst);
        session.storage.fail_at.store(1, Ordering::SeqCst);
        let result = session.apply_prepared(plan).await;
        session.storage.fail_at.store(0, Ordering::SeqCst);
        assert_ne!(result.status, ProjectCommandStatus::Applied);
        assert!(!session.recovery_required());
        assert!(matches!(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap(),
            ProjectPreparedCommandOutcome::NotApplied { .. }
        ));
        assert_eq!(session.state, before);
        assert_eq!(session.revision(), revision);
        assert_eq!(session.history_state(), history);
    });
}

async fn real_partial(
    seed: u128,
    applying: bool,
) -> (
    Session,
    PrincipalContext,
    ProjectPreparedOutcomeTicket,
    crate::publication::ProjectHead,
) {
    for boundary in 1..=55 {
        let (mut session, principal, mut ids) = fixture(seed + boundary as u128 * 1000).await;
        let plan = session
            .prepare_command(&request(&session, &principal, &mut ids, "RecoveredOnce"))
            .await
            .unwrap();
        let ticket = plan.outcome_ticket();
        let original = plan.head.clone();
        session.storage.writes.store(0, Ordering::SeqCst);
        session.storage.fail_at.store(boundary, Ordering::SeqCst);
        let result = session.apply_prepared(plan).await;
        session.storage.fail_at.store(0, Ordering::SeqCst);
        if result.status == ProjectCommandStatus::Applied || !session.recovery_required() {
            continue;
        }
        let entry = session
            .prepared_outcomes
            .receipts
            .iter()
            .find(|r| r.ticket.same_preparation(&ticket))
            .unwrap();
        if entry.incomplete_commit.is_none() {
            continue;
        }
        let publisher = crate::publication::ProjectPublisher::new(crate::staging::BorrowedStorage(
            &session.storage,
        ));
        if publisher.head().await.unwrap().as_ref() != Some(&original) {
            continue;
        }
        let settled = publisher.load_state().await.is_ok();
        if settled == applying {
            continue;
        }
        // Verify a real journal exists. A failure before the journal write is not a settled abort witness.
        let journal_root =
            VirtualPath::new(StorageScheme::Project, ".cell/publication/journal").unwrap();
        if session
            .storage
            .list(&journal_root)
            .map_or(true, |entries| entries.is_empty())
        {
            continue;
        }
        return (session, principal, ticket, original);
    }
    panic!("no real requested publication boundary found");
}

#[test]
fn applying_before_head_explicit_recovery_proves_applied_and_keeps_dirty_and_history_guards() {
    pollster::block_on(async {
        let (mut session, principal, ticket, original) = real_partial(3_100_000, true).await;
        assert!(is_unknown(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap()
        ));
        let before = session.state.clone();
        let history = session.history_state();
        let revision = session.revision();
        let mut ids = SequenceIdGenerator::new(3_999_000);
        session.state.working_copies.insert(
            ids.generate(),
            crate::ProjectWorkingCopy {
                domain: "test.confirmed".into(),
                revision: 1,
                bytes: Arc::new(b"confirmed unsaved author".to_vec()).into(),
                dirty: true,
            },
        );
        let dirty = session.state.clone();
        assert!(
            session
                .recover_failed_publication_and_reset_history(revision)
                .await
                .is_err()
        );
        assert_eq!(session.state, dirty);
        assert_eq!(session.history_state(), history);
        assert!(is_unknown(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap()
        ));
        session.state = before;
        assert!(
            session
                .recover_failed_publication_and_reset_history(ProjectRevision::new(
                    revision.value() + 1
                ))
                .await
                .is_err()
        );
        session
            .recover_failed_publication_and_reset_history(revision)
            .await
            .unwrap();
        assert_eq!(session.revision().value(), original.generation + 1);
        assert!(!session.recovery_required());
        assert!(!session.history_state().can_undo);
        assert_eq!(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap(),
            ProjectPreparedCommandOutcome::Applied {
                revision: session.revision()
            }
        );
        let writes = session.storage.writes.load(Ordering::SeqCst);
        let state = session.state.clone();
        assert!(
            session
                .recover_failed_publication_and_reset_history(session.revision())
                .await
                .is_err()
        );
        assert_eq!(session.state, state);
        assert_eq!(session.storage.writes.load(Ordering::SeqCst), writes);
    });
}

#[test]
fn prepared_journal_aborted_by_explicit_recovery_proves_not_applied() {
    pollster::block_on(async {
        let (mut session, principal, ticket, original) = real_partial(3_200_000, false).await;
        let state = session.state.clone();
        let revision = session.revision();
        assert!(is_unknown(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap()
        ));
        session
            .recover_failed_publication_and_reset_history(revision)
            .await
            .unwrap();
        assert_eq!(session.state, state);
        assert_eq!(session.revision().value(), original.generation);
        assert!(matches!(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap(),
            ProjectPreparedCommandOutcome::NotApplied { .. }
        ));
    });
}

#[test]
fn full_head_same_revision_replacement_never_proves_this_command_applied() {
    pollster::block_on(async {
        let (mut session, principal, ticket, original) = real_partial(3_300_000, true).await;
        let mut replacement = original.clone();
        replacement.commit_id = SequenceIdGenerator::new(4_001_000).generate();
        assert_eq!(replacement.generation, original.generation);
        let path = VirtualPath::new(
            StorageScheme::Project,
            crate::publication::PROJECT_HEAD_PATH,
        )
        .unwrap();
        session
            .storage
            .inner
            .write_atomic(
                &path,
                &crate::publication::head_storage_bytes(&replacement).unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        let state = session.state.clone();
        let history = session.history_state();
        let revision = session.revision();
        assert!(
            session
                .recover_failed_publication_and_reset_history(revision)
                .await
                .is_err()
        );
        assert!(session.recovery_required());
        assert_eq!(session.state, state);
        assert_eq!(session.history_state(), history);
        assert!(is_unknown(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap()
        ));
        session
            .storage
            .inner
            .write_atomic(
                &path,
                &crate::publication::head_storage_bytes(&original).unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        session
            .recover_failed_publication_and_reset_history(revision)
            .await
            .unwrap();
        assert!(matches!(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap(),
            ProjectPreparedCommandOutcome::Applied { .. }
        ));
    });
}

#[test]
fn optional_outcome_evidence_failure_does_not_turn_completed_writer_recovery_into_error() {
    pollster::block_on(async {
        let (mut session, principal, ticket, original) = real_partial(3_400_000, true).await;
        let commit = session
            .prepared_outcomes
            .receipts
            .iter()
            .find(|r| r.ticket.same_preparation(&ticket))
            .unwrap()
            .incomplete_commit
            .unwrap();
        let archive = VirtualPath::new(
            StorageScheme::Project,
            format!(".cell/publication/archive/{}.json", commit.as_raw()),
        )
        .unwrap();
        // Let recovery actually install HEAD and complete archive/remove. Damage only
        // optional archived evidence afterwards; the already-installed writer state remains known.
        *session.storage.after_write.lock().unwrap() = Some((
            archive.clone(),
            archive,
            b"{invalid optional outcome evidence".to_vec(),
        ));
        let revision = session.revision();
        session
            .recover_failed_publication_and_reset_history(revision)
            .await
            .unwrap();
        assert_eq!(session.revision().value(), original.generation + 1);
        assert!(!session.recovery_required());
        assert!(!session.history_state().can_undo);
        assert!(is_unknown(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap()
        ));
        let state = session.state.clone();
        let writes = session.storage.writes.load(Ordering::SeqCst);
        for _ in 0..3 {
            assert!(is_unknown(
                session
                    .prepared_command_outcome(&principal, &ticket)
                    .unwrap()
            ));
        }
        assert_eq!(session.state, state);
        assert_eq!(session.storage.writes.load(Ordering::SeqCst), writes);
    });
}

struct UnsupportedQueries;
impl crate::ProjectSessionQueryPort for UnsupportedQueries {
    fn manifest(&self) -> &db::ProjectManifest {
        panic!("no fallback metadata read")
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<crate::ProjectExplorerSnapshot, crate::ProjectSessionPortError> {
        panic!("no fallback snapshot read")
    }
    fn history_state(&self) -> Result<ProjectHistoryState, crate::ProjectSessionPortError> {
        panic!("no fallback history read")
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, crate::ProjectSessionPortError> {
        panic!("no fallback catalog read")
    }
}
#[test]
fn default_provider_and_remote_plan_are_explicitly_unsupported() {
    use crate::ProjectSessionQueryPort;
    pollster::block_on(async {
        let (session, principal, mut ids) = fixture(3_500_000).await;
        let plan = session
            .prepare_command(&request(&session, &principal, &mut ids, "Unsupported"))
            .await
            .unwrap();
        let ticket = plan.outcome_ticket();
        assert_eq!(
            UnsupportedQueries
                .prepared_command_outcome(&ticket)
                .await
                .unwrap_err()
                .code(),
            crate::ProjectSessionErrorCode::Unsupported
        );
        let remote = crate::ProjectPreparedCommand {
            preview: crate::ProjectCommandPreview {
                command_id: ticket.command_id(),
                expected_revision: session.revision(),
                changes: vec![],
                affected_assets: vec![],
                semantic_mapping: vec![],
                imported_assets: Default::default(),
            },
            body: crate::prepared::PreparedCommandBody::Remote {
                session: "remote".into(),
                token: "opaque".into(),
                binding: db::BlobId::for_bytes(b"opaque"),
            },
        };
        assert_eq!(
            remote.outcome_ticket().unwrap_err().code(),
            crate::ProjectSessionErrorCode::Unsupported
        );
    });
}

#[test]
fn ordinary_reload_does_not_substitute_for_explicit_prepared_outcome_recovery() {
    pollster::block_on(async {
        let (mut session, principal, ticket, _) = real_partial(3_600_000, true).await;
        assert!(!session.has_uncommitted_changes());
        session.reload_from_storage().await.unwrap();
        assert!(matches!(
            session
                .prepared_command_outcome(&principal, &ticket)
                .unwrap(),
            ProjectPreparedCommandOutcome::Unknown {
                reason: ProjectPreparedOutcomeUnknownReason::PublicationUncertain
            }
        ));
    });
}

#[path = "prepared_outcome_cancel_tests.rs"]
mod cancellation;
