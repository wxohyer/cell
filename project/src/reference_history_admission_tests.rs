//! R1c 定向回归：候选的 CPU 准入不拥有作者权威；回执与冷开由独立 oracle 核对。
//! 本文件只定义测试；执行与通过收据由独立 QA 提供。
use super::*;
use crate::reference_format as refs;

fn head_bytes(f: &Fixture) -> Vec<u8> {
    std::fs::read(f.root.join(crate::publication::PROJECT_HEAD_PATH)).unwrap()
}

fn assert_remaining_does_not_grow(before: refs::BudgetAllowance, after: refs::BudgetAllowance) {
    assert!(after.visits <= before.visits, "visit budget was refreshed");
    assert!(
        after.logical_io <= before.logical_io,
        "logical IO budget was refreshed"
    );
    assert!(after.work <= before.work, "work budget was refreshed");
    assert!(after.stage <= before.stage, "stage budget was refreshed");
    assert!(
        after.resident <= before.resident,
        "resident budget was refreshed"
    );
}

// 同一 owned 候选一路续接；Maintenance 绝不重建原请求候选。
async fn finish_original(
    f: &mut Fixture,
    request: &ProjectSessionEditRequest,
    mut step: super::super::ReferencePrepareStep<SystemIdGenerator>,
) -> ProjectPreparedSessionEdit<SystemIdGenerator> {
    use super::super::ReferencePrepareStep;
    let calls = reducer_invocations();
    let mut previous_remaining: Option<refs::BudgetAllowance> = None;
    for _ in 0..1024 {
        step = match step {
            ReferencePrepareStep::Resource { task } => {
                let storage = f.session.storage.clone();
                let completion = task.run(&storage).await;
                f.session.continue_reference_resource(completion).unwrap()
            }
            ReferencePrepareStep::History { candidate, task } => {
                assert_eq!(&candidate.request, request);
                let before = task.probe_for_test().unwrap();
                if let Some(previous) = previous_remaining {
                    assert_remaining_does_not_grow(previous, before.remaining);
                }
                let entry = candidate.entry_reference_for_test();
                task.drive().await.unwrap();
                let after = task.probe_for_test().unwrap();
                assert_remaining_does_not_grow(before.remaining, after.remaining);
                assert_eq!(candidate.entry_reference_for_test(), entry);
                assert!(after.steps >= before.steps);
                previous_remaining = Some(after.remaining);
                f.session.continue_reference_candidate(candidate).unwrap()
            }
            ReferencePrepareStep::Project { prepared, task } => {
                task.drive().await.unwrap();
                f.session.continue_reference_prepared(prepared).unwrap()
            }
            ReferencePrepareStep::Maintenance { ticket, prepared } => {
                f.session
                    .validate_reference_maintenance(&ticket, request)
                    .unwrap();
                f.session.flush_recovery().await.unwrap();
                f.session
                    .validate_reference_maintenance(&ticket, request)
                    .unwrap();
                let prepared =
                    prepared.expect("maintenance must retain the original prepared candidate");
                f.session.continue_reference_prepared(prepared).unwrap()
            }
            ReferencePrepareStep::Ready(plan) => {
                assert_eq!(
                    reducer_invocations(),
                    calls,
                    "continuation reinterpreted the original command"
                );
                return plan;
            }
        };
        assert_eq!(reducer_invocations(), calls);
    }
    panic!("original candidate did not finish within bounded continuation count")
}

#[test]
fn history_admission_original_candidate_preserves_authority_then_cold_receipt() {
    pollster::block_on(async {
        use super::super::ReferencePrepareStep;
        let mut f = Fixture::new().await;
        let request = f.request(f.a, 7).await;
        let source_state = serde_json::to_value(&f.session.state).unwrap();
        let source_history = f.session.history.clone();
        let source_cursor = f.session.edit_cursor();
        let source_head = head_bytes(&f);
        let ReferencePrepareStep::History { candidate, task } =
            f.session.reference_prepare_step(&request).unwrap()
        else {
            panic!(
                "reference command must expose owned history admission before terminal preparation"
            )
        };
        let calls = reducer_invocations();
        // 中断消费后仍保存原候选与原task；没有重建future或重跑prepare。
        assert_eq!(task.step().unwrap(), refs::ProjectionStep::More);
        assert_eq!(
            serde_json::to_value(&f.session.state).unwrap(),
            source_state
        );
        assert_same_history(&source_history, &f.session.history);
        assert_eq!(f.session.edit_cursor(), source_cursor);
        assert_eq!(head_bytes(&f), source_head);
        assert!(f.session.reference_cached_edit(&request).is_none());
        assert_eq!(reducer_invocations(), calls);
        let plan = finish_original(
            &mut f,
            &request,
            ReferencePrepareStep::History { candidate, task },
        )
        .await;
        assert_eq!(plan.reference_request(), Some(&request));
        assert_eq!(
            serde_json::to_value(&f.session.state).unwrap(),
            source_state
        );
        assert_same_history(&source_history, &f.session.history);
        let accepted = f.session.apply_prepared_session_edit(plan).await;
        assert_eq!(accepted.command_id, request.command.command_id);
        assert_eq!(
            accepted.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{accepted:?}"
        );
        assert_eq!(accepted.from, source_cursor);
        assert_eq!(accepted.to.seq, source_cursor.seq + 1);
        assert_eq!(reducer_invocations(), calls);
        assert_eq!(
            f.session.reference_cached_edit(&request),
            Some(accepted.clone())
        );
        let entry = f
            .session
            .history
            .next_undo()
            .unwrap()
            .reference_entry()
            .unwrap()
            .reference
            .clone();
        assert_eq!(
            Body::checked(f.author(f.a).await.bytes.materialize(MAX as usize).unwrap())
                .unwrap()
                .value,
            7
        );
        f.assert_b_unchanged().await;
        f.session.flush_recovery().await.unwrap();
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
        assert_eq!(cold.edit_cursor(), accepted.to);
        assert_eq!(
            Body::checked(
                cold.read_domain_document(&f.principal, f.a)
                    .await
                    .unwrap()
                    .bytes
                    .materialize(MAX as usize)
                    .unwrap()
            )
            .unwrap()
            .value,
            7
        );
        assert_eq!(
            cold.history
                .next_undo()
                .unwrap()
                .reference_entry()
                .unwrap()
                .reference,
            entry
        );
        assert_eq!(cold.reference_cached_edit(&request), Some(accepted));
    });
}

#[test]
fn history_admission_rejects_old_candidate_after_real_edit_or_same_cursor_noop() {
    pollster::block_on(async {
        use super::super::ReferencePrepareStep;
        for change in [0, 3] {
            let mut f = Fixture::new().await;
            let original = f.request(f.a, 9).await;
            let ReferencePrepareStep::History { candidate, task } =
                f.session.reference_prepare_step(&original).unwrap()
            else {
                panic!("owned history candidate required")
            };
            assert_eq!(task.step().unwrap(), refs::ProjectionStep::More);
            let intervening = f.request(f.a, change).await;
            let result = f.session.accept_in_session(&intervening).await;
            assert_eq!(
                result.status,
                ProjectSessionEditStatus::AcceptedInSession,
                "{result:?}"
            );
            if change == 0 {
                assert_eq!(result.from, result.to);
            }
            let authority = serde_json::to_value(&f.session.state).unwrap();
            let history = f.session.history.clone();
            let cursor = f.session.edit_cursor();
            let head = head_bytes(&f);
            task.drive().await.unwrap();
            let error = match f.session.continue_reference_candidate(candidate) {
                Err(error) => error,
                Ok(_) => panic!("old candidate must not refresh its original source"),
            };
            assert_eq!(error.code, ProjectErrorCode::RevisionConflict, "{error:?}");
            assert_eq!(serde_json::to_value(&f.session.state).unwrap(), authority);
            assert_same_history(&history, &f.session.history);
            assert_eq!(f.session.edit_cursor(), cursor);
            assert_eq!(head_bytes(&f), head);
            assert!(f.session.reference_cached_edit(&original).is_none());
            assert_eq!(
                Body::checked(f.author(f.a).await.bytes.materialize(MAX as usize).unwrap())
                    .unwrap()
                    .value,
                change
            );
        }
    });
}

#[test]
fn history_admission_reuses_accepted_pending_nodes_before_any_flush() {
    pollster::block_on(async {
        use super::super::ReferencePrepareStep;
        let mut f = Fixture::new().await;
        let head = head_bytes(&f);
        let mut expected_entries = Vec::new();
        for value in 1..=48 {
            let request = f.request(f.a, value).await;
            f.accept(&request).await;
            expected_entries.push(f.session.history.next_undo().unwrap().id);
        }
        assert_eq!(f.session.recovery_synced_seq, 0);
        assert_eq!(head_bytes(&f), head);
        let original = f.request(f.a, 49).await;
        let ReferencePrepareStep::History { candidate, task } =
            f.session.reference_prepare_step(&original).unwrap()
        else {
            panic!("history admission required")
        };
        let calls = reducer_invocations();
        let first = task.probe_for_test().unwrap();
        let mut previous = first.remaining;
        let mut more_count = 0;
        loop {
            let progress = task.step().unwrap();
            let probe = task.probe_for_test().unwrap();
            assert_remaining_does_not_grow(previous, probe.remaining);
            previous = probe.remaining;
            assert_eq!(reducer_invocations(), calls);
            if progress == refs::ProjectionStep::Ready {
                break;
            }
            more_count += 1;
            assert!(more_count < 100_000, "history task did not finish");
        }
        assert!(
            more_count > 1,
            "fixture must observe repeated real More steps"
        );
        let done = task.probe_for_test().unwrap();
        assert_remaining_does_not_grow(first.remaining, done.remaining);
        assert!(
            done.history_encoded < 48,
            "an accepted pending tree was fully reencoded: {} nodes",
            done.history_encoded
        );
        assert!(
            done.history_visits > 0,
            "the observer must record real history projection work"
        );
        assert_eq!(reducer_invocations(), calls);
        assert_eq!(f.session.recovery_synced_seq, 0);
        let step = f.session.continue_reference_candidate(candidate).unwrap();
        let plan = finish_original(&mut f, &original, step).await;
        let result = f.session.apply_prepared_session_edit(plan).await;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{result:?}"
        );
        let (actual, redo) = f.session.history.entries_for_backup();
        assert!(redo.is_empty());
        assert_eq!(actual.len(), 49);
        assert_eq!(
            actual
                .iter()
                .take(48)
                .map(|entry| entry.id)
                .collect::<Vec<_>>(),
            expected_entries
        );
        assert_eq!(f.session.recovery_synced_seq, 0);
        assert_eq!(head_bytes(&f), head);
    });
}

#[test]
fn history_count_limit_keeps_original_newest_entries_and_cold_order() {
    pollster::block_on(async {
        // 正式 open 的真实 HistoryLimits；不改 quota、pending 或权威 root 来造 trim。
        let Fixture {
            _temp,
            root,
            session,
            principal,
            a,
            b,
            original_b,
        } = Fixture::new().await;
        let project = session.state.catalog.project_id;
        drop(session);
        let workspace = db::ProjectWorkspace::open(&root).unwrap();
        let lease = Arc::new(Mutex::new(
            ProjectWriteLease::acquire(workspace.layout(), project).unwrap(),
        ));
        let limits = db::HistoryLimits::new(3, 64 * 1024 * 1024).unwrap();
        let session = ProjectResourceSession::open_with_domains(
            FaultFs::new(&root),
            ProjectAccessMode::Writable,
            SystemIdGenerator,
            limits,
            vec![Arc::new(Adapter)],
            Some(ProjectReferenceWriterGuard::native(lease)),
        )
        .await
        .unwrap();
        let mut f = Fixture {
            _temp,
            root,
            session,
            principal,
            a,
            b,
            original_b,
        };
        let mut oracle = Vec::new();
        for value in 1..=7 {
            let request = f.request(f.a, value).await;
            let step = f.session.reference_prepare_step(&request).unwrap();
            let plan = finish_original(&mut f, &request, step).await;
            let result = f.session.apply_prepared_session_edit(plan).await;
            assert_eq!(result.command_id, request.command.command_id);
            assert_eq!(
                result.status,
                ProjectSessionEditStatus::AcceptedInSession,
                "{result:?}"
            );
            oracle.push(f.session.history.next_undo().unwrap().id);
            if oracle.len() > 3 {
                oracle.remove(0);
            }
            let (undo, redo) = f.session.history.entries_for_backup();
            assert!(redo.is_empty());
            assert_eq!(
                undo.iter().map(|entry| entry.id).collect::<Vec<_>>(),
                oracle
            );
        }
        let newest = f
            .session
            .history
            .next_undo()
            .unwrap()
            .reference_entry()
            .unwrap()
            .reference
            .clone();
        f.session.flush_recovery().await.unwrap();
        let cold = ProjectResourceSession::open_with_domains(
            FaultFs::new(&f.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            limits,
            vec![Arc::new(Adapter)],
            None,
        )
        .await
        .unwrap();
        let (undo, redo) = cold.history.entries_for_backup();
        assert!(redo.is_empty());
        assert_eq!(
            undo.iter().map(|entry| entry.id).collect::<Vec<_>>(),
            oracle
        );
        assert_eq!(
            cold.history
                .next_undo()
                .unwrap()
                .reference_entry()
                .unwrap()
                .reference,
            newest
        );
        assert_eq!(
            Body::checked(
                cold.read_domain_document(&f.principal, f.a)
                    .await
                    .unwrap()
                    .bytes
                    .materialize(MAX as usize)
                    .unwrap()
            )
            .unwrap()
            .value,
            7
        );
        f.assert_b_unchanged().await;
    });
}
