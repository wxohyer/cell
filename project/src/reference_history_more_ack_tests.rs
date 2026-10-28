//! pending fixture子模块：必须在History More中确认原已接受前缀。
use super::*;
use crate::reference_format as refs;

#[test]
fn ordinary_prefix_ack_during_history_more_keeps_original_candidate_and_full_order() {
    pollster::block_on(async {
        use super::super::ReferencePrepareStep;
        let mut f = Fixture::new().await;
        let mut order = Vec::new();
        for value in 1..=8 {
            let request = f.request(f.a, value).await;
            f.accept(&request).await;
            order.push(f.session.history.next_undo().unwrap().id);
        }
        assert_eq!(f.session.recovery_synced_seq, 0);
        let original = f.request(f.a, 9).await;
        let source = source_pair(&f.session).0;
        let history = f.session.history.clone();
        let cursor = f.session.edit_cursor();
        let ReferencePrepareStep::History { candidate, task } =
            f.session.reference_prepare_step(&original).unwrap()
        else {
            panic!("owned history candidate required")
        };
        let entry = candidate.entry_reference_for_test().unwrap();
        let calls = reducer_invocations();
        assert_eq!(task.step().unwrap(), refs::ProjectionStep::More);
        // 先More，后真实freeze/prepare/persist/ack；绝不先完成候选再假装ACK并行。
        let prefix = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        prefix.persist(&f.session.storage).await.unwrap();
        assert_eq!(f.session.ack_recovery_batch(prefix).unwrap(), cursor.seq);
        assert_eq!(source_pair(&f.session).0, source);
        assert_same_history(&history, &f.session.history);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.recovery_synced_seq, cursor.seq);
        assert!(f.session.reference_cached_edit(&original).is_none());
        assert_eq!(reducer_invocations(), calls);
        let mut step = ReferencePrepareStep::History { candidate, task };
        let mut rounds = 0;
        let plan = loop {
            rounds += 1;
            assert!(rounds < 32);
            step = match step {
                ReferencePrepareStep::Resource { task } => {
                    let storage = f.session.storage.clone();
                    let completion = task.run(&storage).await;
                    f.session.continue_reference_resource(completion).unwrap()
                }
                ReferencePrepareStep::History { candidate, task } => {
                    assert_eq!(candidate.request, original);
                    assert_eq!(candidate.entry_reference_for_test(), Some(entry.clone()));
                    task.drive().await.unwrap();
                    f.session.continue_reference_candidate(candidate).unwrap()
                }
                ReferencePrepareStep::Project { prepared, task } => {
                    task.drive().await.unwrap();
                    f.session.continue_reference_prepared(prepared).unwrap()
                }
                ReferencePrepareStep::Ready(plan) => break plan,
                ReferencePrepareStep::Maintenance { .. } => {
                    panic!("ordinary acknowledged eight-entry prefix must not require reprepare")
                }
            };
            assert_eq!(reducer_invocations(), calls);
        };
        assert_eq!(plan.reference_request(), Some(&original));
        assert_eq!(
            plan.reference_event_for_test().unwrap().facts.entry,
            Some(entry.clone())
        );
        let accepted = f.session.apply_prepared_session_edit(plan).await;
        assert_eq!(
            accepted.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{accepted:?}"
        );
        assert_eq!(accepted.command_id, original.command.command_id);
        assert_eq!(accepted.from, cursor);
        assert_eq!(accepted.to.seq, cursor.seq + 1);
        assert_eq!(reducer_invocations(), calls);
        order.push(f.session.history.next_undo().unwrap().id);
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
        for session in [&f.session, &cold] {
            let (undo, redo) = session.history.entries_for_backup();
            assert!(redo.is_empty());
            assert_eq!(undo.iter().map(|entry| entry.id).collect::<Vec<_>>(), order);
            assert_eq!(
                session
                    .history
                    .next_undo()
                    .unwrap()
                    .reference_entry()
                    .unwrap()
                    .reference,
                entry
            );
            assert_eq!(session.edit_cursor(), accepted.to);
            assert_eq!(
                session.reference_cached_edit(&original),
                Some(accepted.clone())
            );
            let body = session
                .read_domain_document(&f.principal, f.a)
                .await
                .unwrap();
            assert_eq!(
                Body::checked(body.bytes.materialize(MAX as usize).unwrap())
                    .unwrap()
                    .value,
                9
            );
            let untouched = session
                .read_domain_document(&f.principal, f.b)
                .await
                .unwrap();
            assert_eq!(
                untouched.bytes.materialize(MAX as usize).unwrap(),
                f.original_b.as_slice()
            );
        }
    });
}
