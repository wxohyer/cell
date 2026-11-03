//! R1b-B 差异门：真实 Fs/Core fixture，接受事实与持久投影分别断言。
//! Native/Web Host 锁释放与实际事件循环让出另由 Host 验收覆盖。
use super::*;
use crate::reference_format as refs;
use std::future::Future;

fn physical_head(session: &Session) -> Vec<u8> {
    session
        .storage
        .read(
            &VirtualPath::new(
                StorageScheme::Project,
                crate::publication::PROJECT_HEAD_PATH,
            )
            .unwrap(),
            &OperationContext::default(),
        )
        .unwrap()
}

fn history_request(f: &Fixture, command: ProjectCommand) -> ProjectSessionEditRequest {
    ProjectSessionEditRequest {
        expected: f.session.edit_cursor(),
        command: ProjectCommandRequest {
            command_id: SystemIdGenerator.generate(),
            expected_revision: f.session.revision(),
            principal: f.principal.clone(),
            label: "R1b deferred history fixture".into(),
            merge_key: None,
            dry_run: false,
            command,
        },
    }
}

#[test]
fn deferred_acceptance_keeps_author_history_and_original_results_without_derived_objects() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let head = physical_head(&f.session);
        let mut previous_state = f.session.reference.as_ref().unwrap().state_root.clone();
        let mut previous_frame = f
            .session
            .reference
            .as_ref()
            .unwrap()
            .latest_frame
            .as_ref()
            .map(|frame| frame.digest);
        let original = f.request(f.a, 1).await;
        let source_state = serde_json::to_value(&f.session.state).unwrap();
        let source_history = f.session.history.clone();
        let plan = f.session.prepare_session_edit(&original).await.unwrap();
        let prepared_calls = reducer_invocations();
        assert_eq!(plan.reference_request(), Some(&original));
        assert_eq!(
            serde_json::to_value(&f.session.state).unwrap(),
            source_state
        );
        assert_same_history(&source_history, &f.session.history);
        assert!(f.session.reference_cached_edit(&original).is_none());
        let first = f.session.apply_prepared_session_edit(plan).await;
        assert_eq!(
            first.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{first:?}"
        );
        assert_eq!(first.command_id, original.command.command_id);
        assert_eq!(
            reducer_invocations(),
            prepared_calls,
            "apply must consume the original candidate"
        );
        let first_history = f.session.history.clone();
        let undo = history_request(&f, ProjectCommand::Undo);
        let undone = f.session.accept_in_session(&undo).await;
        assert_eq!(
            undone.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{undone:?}"
        );
        assert_eq!(
            Body::checked(f.author(f.a).await.bytes.materialize(MAX as usize).unwrap())
                .unwrap()
                .value,
            0
        );
        let redo = history_request(&f, ProjectCommand::Redo);
        let redone = f.session.accept_in_session(&redo).await;
        assert_eq!(
            redone.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{redone:?}"
        );
        let (before_undo, before_redo) = first_history.entries_for_backup();
        let (after_undo, after_redo) = f.session.history.entries_for_backup();
        assert_eq!(before_undo.len(), after_undo.len());
        assert_eq!(before_redo.len(), after_redo.len());
        for (before, after) in before_undo
            .into_iter()
            .zip(after_undo)
            .chain(before_redo.into_iter().zip(after_redo))
        {
            assert_eq!(before.id, after.id);
            assert!(
                std::ptr::eq(before, after),
                "Redo must reuse each original immutable EntryArc"
            );
        }
        let noop = f.request(f.a, 1).await;
        let noop_history = f.session.history.clone();
        let nooped = f.session.accept_in_session(&noop).await;
        assert_eq!(
            nooped.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{nooped:?}"
        );
        assert_eq!(nooped.from, nooped.to);
        assert_same_history(&noop_history, &f.session.history);
        let tickets = reservations(&f.session);
        assert_eq!(tickets.len(), 4);
        for ticket in &tickets {
            assert!(ticket.objects().refs.keys().all(|(role, _)| !matches!(
                role,
                refs::Role::IndexNode | refs::Role::StateRoot | refs::Role::WalFrame
            )));
            for role in [
                refs::Role::Request,
                refs::Role::Diff,
                refs::Role::TerminalResult,
            ] {
                assert!(
                    ticket
                        .objects()
                        .refs
                        .keys()
                        .any(|(actual, _)| *actual == role),
                    "accepted facts missing {role:?}"
                );
            }
        }
        for (request, result) in [
            (&original, &first),
            (&undo, &undone),
            (&redo, &redone),
            (&noop, &nooped),
        ] {
            assert_eq!(
                f.session.reference_cached_edit(request),
                Some(result.clone())
            );
            assert_eq!(
                f.session.edit_receipts[&request.command.command_id].0,
                *request
            );
            assert_eq!(
                f.session.edit_receipts[&request.command.command_id].1,
                *result
            );
        }
        let author = f.author(f.a).await;
        assert_eq!(
            Body::checked(author.bytes.materialize(MAX as usize).unwrap())
                .unwrap()
                .value,
            1
        );
        assert!(author.dirty);
        assert_eq!(physical_head(&f.session), head);
        assert_eq!(f.session.recovery_synced_seq, 0);
        f.assert_b_unchanged().await;
        let history = f.session.history.clone();
        f.session.flush_recovery().await.unwrap();
        assert_same_history(&history, &f.session.history);
        assert!(reservations(&f.session).is_empty());
        let project = f.session.state.catalog.project_id;
        for (ticket, request) in tickets.iter().zip([&original, &undo, &redo, &noop]) {
            let facts = ticket
                .facts()
                .expect("small ordinary event retains its original immutable facts");
            let projected = ticket
                .projected()
                .expect("ACK must retain an exact mapping for every original ordinal");
            let frame: refs::WalFrame = refs::read_mixed(
                &f.session.storage,
                &projected.objects,
                &projected.frame,
                project,
                refs::Role::WalFrame,
                &mut refs::Budget::cold(),
            )
            .await
            .unwrap();
            assert_eq!(frame.sequence, ticket.sequence);
            assert_eq!(frame.command_id, request.command.command_id);
            assert_eq!(frame.command_id, facts.command_id);
            assert_eq!(frame.binding, facts.binding);
            assert_eq!(frame.from, facts.from);
            assert_eq!(frame.to, facts.to);
            assert_eq!(frame.entry, facts.entry);
            assert_eq!(
                serde_json::to_value(&frame.kind).unwrap(),
                serde_json::to_value(&facts.kind).unwrap()
            );
            assert_eq!(frame.source, previous_state);
            assert_eq!(frame.previous, previous_frame);
            assert_eq!(frame.state, projected.state);
            assert_eq!(frame.terminal, facts.terminal);
            assert!(frame.save.is_none());
            let exact_new_objects: Vec<_> = projected
                .refs
                .iter()
                .filter(|reference| **reference != projected.frame)
                .cloned()
                .collect();
            assert_eq!(
                frame.new_objects, exact_new_objects,
                "each original wire carries its own complete exact refs"
            );
            let state: refs::StateRoot = refs::read_mixed(
                &f.session.storage,
                &projected.objects,
                &projected.state,
                project,
                refs::Role::StateRoot,
                &mut refs::Budget::cold(),
            )
            .await
            .unwrap();
            assert_eq!(state.cursor, facts.to);
            assert_eq!(state.saved_through, facts.saved_through);
            assert_eq!(state.history, facts.history);
            assert_eq!(state.catalog, facts.catalog);
            assert_eq!(state.settings, facts.settings);
            assert_eq!(state.expired_result_snapshots_through, facts.expired);
            for (actual, frozen_index) in
                [&state.author, &state.saved, &state.images, &state.results]
                    .into_iter()
                    .zip(&facts.indexes)
            {
                let expected = frozen_index
                    .project(
                        project,
                        &mut refs::ObjectBatch::default(),
                        &mut refs::Budget::cold(),
                    )
                    .unwrap();
                assert_eq!(actual.tree, expected.tree);
                assert_eq!(actual.count, expected.count);
            }
            previous_state = projected.state.clone();
            previous_frame = Some(projected.frame.digest);
        }
    });
}

#[test]
fn readonly_save_projection_preserves_head_and_cannot_confirm_an_existing_flush_observer() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let original = f.request(f.a, 1).await;
        f.accept(&original).await;
        let n = f.session.edit_cursor();
        let observer = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        let publisher = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        let head = physical_head(&f.session);
        let generation = f
            .session
            .reference
            .as_ref()
            .unwrap()
            .head
            .head
            .storage_generation;
        let history = f.session.history.clone();
        let source = serde_json::to_value(&f.session.state).unwrap();
        let request = source_save_request(&f);
        let super::super::ReferenceSavePrepareStep::Project { ticket, task } = f
            .session
            .begin_reference_save_prepare(&request, n, ProjectSessionSaveHistory::Checkpoint)
            .unwrap()
        else {
            panic!("accepted N must first resolve its pending exact projection")
        };
        let calls_before_projection = reducer_invocations();
        let completion = task.drive().await.unwrap();
        assert_eq!(
            reducer_invocations(),
            calls_before_projection,
            "readonly projection must not reinterpret an accepted command"
        );
        assert_eq!(physical_head(&f.session), head);
        assert_eq!(
            f.session
                .reference
                .as_ref()
                .unwrap()
                .head
                .head
                .storage_generation,
            generation
        );
        assert_eq!(f.session.recovery_synced_seq, 0);
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), source);
        assert_same_history(&history, &f.session.history);
        assert!(
            f.session.ack_recovery_batch(observer).is_err(),
            "encoded N is not a durable ACK"
        );
        assert_eq!(f.session.recovery_synced_seq, 0);
        let super::super::ReferenceSavePrepareStep::Ready(plan) = f
            .session
            .resume_reference_save_prepare(ticket, completion)
            .unwrap()
        else {
            panic!("the original N must now have an exact Save review")
        };
        assert_eq!(plan.expected_edit(), n);
        assert_eq!(
            plan.expected_published_revision(),
            request.expected_revision
        );
        assert_eq!(physical_head(&f.session), head);
        assert_same_history(&history, &f.session.history);
        drop(plan);
        publisher.persist(&f.session.storage).await.unwrap();
        assert_eq!(f.session.ack_recovery_batch(publisher).unwrap(), n.seq);
        assert_eq!(f.session.recovery_synced_seq, n.seq);
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), source);
        assert_same_history(&history, &f.session.history);
        f.assert_b_unchanged().await;
    });
}

#[test]
fn save_projection_ticket_rejects_same_cursor_noop_without_refreshing_original_n() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let original = f.request(f.a, 1).await;
        f.accept(&original).await;
        let n = f.session.edit_cursor();
        let head = physical_head(&f.session);
        let request = source_save_request(&f);
        let super::super::ReferenceSavePrepareStep::Project { ticket, task } = f
            .session
            .begin_reference_save_prepare(&request, n, ProjectSessionSaveHistory::Checkpoint)
            .unwrap()
        else {
            panic!("accepted N must need exact projection")
        };
        let calls_before_poll = reducer_invocations();
        let mut driving = Box::pin(task.drive());
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(matches!(
            driving.as_mut().poll(&mut context),
            std::task::Poll::Pending
        ));
        assert_eq!(reducer_invocations(), calls_before_poll);
        // N已执行真实step后让出，owned task不借用Core；不代替实际Host mutex/borrow验收。
        let noop = f.request(f.a, 1).await;
        let history = f.session.history.clone();
        let nooped = f.session.accept_in_session(&noop).await;
        assert_eq!(nooped.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(nooped.from, n);
        assert_eq!(nooped.to, n);
        assert_same_history(&history, &f.session.history);
        let calls_before_completion = reducer_invocations();
        let completion = driving.await.unwrap();
        assert_eq!(
            reducer_invocations(),
            calls_before_completion,
            "continuation must not reinterpret the original N or the later noop"
        );
        let error = f
            .session
            .resume_reference_save_prepare(ticket, completion)
            .err()
            .expect("same-cursor ResultOnly invalidates original Save N");
        assert_eq!(error.code, ProjectErrorCode::RevisionConflict);
        assert_eq!(physical_head(&f.session), head);
        assert_eq!(f.session.recovery_synced_seq, 0);
        assert_eq!(f.session.edit_cursor(), n);
        assert_eq!(reservations(&f.session).len(), 2);
        assert_same_history(&history, &f.session.history);
        assert_eq!(f.session.reference_cached_edit(&noop), Some(nooped));
        f.assert_b_unchanged().await;
    });
}

#[test]
fn index_step_errors_keep_original_pending_node_and_child_refs_for_the_same_owner_retry() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        for _ in 0..17 {
            let request = f.request(f.a, 0).await;
            let result = f.session.accept_in_session(&request).await;
            assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
            assert_eq!(result.from, result.to);
        }
        let runtime = f.session.reference.as_ref().unwrap();
        let project = runtime.project;
        let index = runtime.results.clone();
        assert_eq!(index.len(), 17);
        let mut expected = refs::ObjectBatch::default();
        let expected_root = index
            .project(project, &mut expected, &mut refs::Budget::cold())
            .unwrap();
        assert_eq!(
            expected.index_node_count(),
            3,
            "17 result keys form two leaves and one branch"
        );
        // 0=root Enter visit；1=第一leaf encode；3=两个child完成后的branch Leave encode。
        for successful_steps in [0, 1, 3] {
            let mut owner = refs::Budget::cold();
            let mut prefix = owner.take_allowance(100, 0, 16 << 20, 16 << 20, 0).unwrap();
            let mut retry = owner
                .take_allowance(
                    u64::from(successful_steps != 0),
                    0,
                    if successful_steps == 0 { 0 } else { 16 << 20 },
                    0,
                    0,
                )
                .unwrap();
            let mut stepper = index.projection_stepper(&mut prefix).unwrap();
            let mut actual = refs::ObjectBatch::default();
            for _ in 0..successful_steps {
                assert_eq!(
                    stepper.step(project, &mut actual, &mut prefix).unwrap(),
                    refs::ProjectionStep::More
                );
            }
            let before_refs = actual.refs.clone();
            let before_objects = actual.objects.clone();
            let before_registered = actual.index_node_count();
            assert!(
                stepper.step(project, &mut actual, &mut retry).is_err(),
                "real budget failure at step {successful_steps}"
            );
            assert_eq!(actual.refs, before_refs);
            assert_eq!(actual.objects, before_objects);
            assert_eq!(actual.index_node_count(), before_registered);
            assert!(stepper.result().is_err());
            if successful_steps != 0 {
                // audit/count已真实收费，而stage=0拒绝输出分配；已花work不得退款。
                assert!(retry.take_allowance(0, 0, 16 << 20, 0, 0).is_err());
                if successful_steps == 1 {
                    assert!(
                        retry.take_allowance(1, 0, 0, 0, 0).is_err(),
                        "failed leaf encoding keeps its charged visit"
                    );
                }
            }
            // 只从同一个原owner补当前失败phase的余量；不重建stepper，不重建事实/ID。
            retry
                .fund_from(&mut owner, 100, 0, 16 << 20, 16 << 20, 0)
                .unwrap();
            let mut ready = false;
            for _ in 0..16 {
                let encoded_before = actual.index_node_count();
                let step = stepper.step(project, &mut actual, &mut retry).unwrap();
                assert!(
                    actual.index_node_count() - encoded_before <= 1,
                    "one continuation may encode at most one actual IndexNode"
                );
                if step == refs::ProjectionStep::Ready {
                    ready = true;
                    break;
                }
            }
            assert!(
                ready,
                "original three-node tree must finish without restarting"
            );
            let actual_root = stepper.result().unwrap();
            assert_eq!(actual_root.tree, expected_root.tree);
            assert_eq!(actual_root.count, expected_root.count);
            assert_eq!(actual.refs, expected.refs);
            assert_eq!(actual.objects, expected.objects);
            assert_eq!(actual.index_node_count(), expected.index_node_count());
        }
        assert_eq!(reservations(&f.session).len(), 17);
        assert_eq!(f.session.recovery_synced_seq, 0);
        f.assert_b_unchanged().await;
    });
}

#[test]
fn polled_readonly_projection_can_be_cancelled_at_more_and_resumed_for_the_original_ticket() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let request = f.request(f.a, 1).await;
        f.accept(&request).await;
        let n = f.session.edit_cursor();
        let head = physical_head(&f.session);
        let tickets = reservations(&f.session);
        let history = f.session.history.clone();
        let save = source_save_request(&f);
        let super::super::ReferenceSavePrepareStep::Project { ticket, task } = f
            .session
            .begin_reference_save_prepare(&save, n, ProjectSessionSaveHistory::Checkpoint)
            .unwrap()
        else {
            panic!("accepted N requires an owned readonly projection task")
        };
        let observer = task.clone();
        let initial = observer.probe().unwrap();
        assert!(initial.parent.is_some() && initial.publication.is_some());
        let calls_before_poll = reducer_invocations();
        let mut driving = Box::pin(task.drive());
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(
            matches!(
                driving.as_mut().poll(&mut context),
                std::task::Poll::Pending
            ),
            "drive must perform a real step then yield Pending before cancellation"
        );
        assert_eq!(reducer_invocations(), calls_before_poll);
        drop(driving);
        let cancelled = observer.probe().unwrap();
        assert_eq!(initial.identity, cancelled.identity);
        assert!(cancelled.steps > initial.steps);
        assert_eq!(physical_head(&f.session), head);
        assert_eq!(f.session.recovery_synced_seq, 0);
        assert_eq!(f.session.edit_cursor(), n);
        assert_same_history(&history, &f.session.history);
        assert_same_tickets(&tickets, &reservations(&f.session));
        let super::super::ReferenceSavePrepareStep::Project {
            ticket: replacement_ticket,
            task,
        } = f
            .session
            .begin_reference_save_prepare(&save, n, ProjectSessionSaveHistory::Checkpoint)
            .unwrap()
        else {
            panic!("the one completed step cannot have projected the complete event")
        };
        drop(replacement_ticket);
        let resumed = task.probe().unwrap();
        assert_eq!(resumed.identity, cancelled.identity);
        assert_eq!(resumed.steps, cancelled.steps);
        assert_eq!(resumed.parent, cancelled.parent);
        assert_eq!(resumed.projection, cancelled.projection);
        assert_eq!(resumed.publication, cancelled.publication);
        let calls_before_projection = reducer_invocations();
        let completion = task.drive().await.unwrap();
        assert_eq!(
            reducer_invocations(),
            calls_before_projection,
            "readonly projection must not reinterpret an accepted command"
        );
        let super::super::ReferenceSavePrepareStep::Ready(plan) = f
            .session
            .resume_reference_save_prepare(ticket, completion)
            .unwrap()
        else {
            panic!("the original ticket must finish after cancellation of its observer")
        };
        assert_eq!(plan.expected_edit(), n);
        assert_eq!(plan.expected_published_revision(), save.expected_revision);
        assert_eq!(physical_head(&f.session), head);
        assert_eq!(f.session.recovery_synced_seq, 0);
        assert_same_history(&history, &f.session.history);
        assert_same_tickets(&tickets, &reservations(&f.session));
        f.assert_b_unchanged().await;
    });
}

#[test]
fn unaccepted_candidate_projection_cannot_replace_same_ordinal_accepted_command() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let head = physical_head(&f.session);
        let request_a = f.request(f.a, 1).await;
        let mut candidate_a = f.session.prepare_reference_edit(&request_a).unwrap();
        let facts_a = candidate_a.event_for_test().facts.clone();
        let task_a = candidate_a
            .projection_task(f.session.reference.as_ref().unwrap())
            .unwrap();
        let task_a_observer = task_a.clone();
        let calls = reducer_invocations();
        task_a.drive().await.unwrap();
        assert_eq!(reducer_invocations(), calls);
        candidate_a.refine_exact_projection().unwrap();
        let projected_a = facts_a.projected.get().unwrap().clone();
        assert_eq!(f.session.reference.as_ref().unwrap().sequence, 0);
        assert!(reservations(&f.session).is_empty());
        assert_eq!(physical_head(&f.session), head);

        let request_b = f.request(f.a, 2).await;
        assert_ne!(request_a.command.command_id, request_b.command.command_id);
        f.accept(&request_b).await;
        let facts_b = reservations(&f.session)[0].facts().unwrap().clone();
        assert_eq!(facts_a.live_after, facts_b.live_after);
        assert!(!Arc::ptr_eq(&facts_a, &facts_b));
        assert_ne!(facts_a.command_id, facts_b.command_id);
        assert!(facts_b.projected.get().is_none());
        assert!(
            f.session
                .reference
                .as_ref()
                .unwrap()
                .projection_source()
                .is_none()
        );
        let task_b = f
            .session
            .reference
            .as_ref()
            .unwrap()
            .freeze_prefix_projection()
            .unwrap();
        let original_b = task_b.probe().unwrap();
        let rejected = f.session.apply_reference_edit(candidate_a);
        assert_eq!(rejected.status, ProjectSessionEditStatus::Conflict);
        assert!(
            rejected
                .diagnostics
                .iter()
                .any(|d| d.code == ProjectErrorCode::RevisionConflict)
        );
        drop(task_a_observer);
        assert_eq!(task_b.probe().unwrap().identity, original_b.identity);
        assert!(f.session.reference_cached_edit(&request_a).is_none());
        let calls = reducer_invocations();
        task_b.drive().await.unwrap();
        assert_eq!(reducer_invocations(), calls);
        let projected_b = facts_b.projected.get().unwrap();
        assert_ne!(projected_a.state, projected_b.state);
        let source_b = f
            .session
            .reference
            .as_ref()
            .unwrap()
            .projection_source()
            .unwrap();
        assert_eq!(source_b.state, projected_b.state);
        assert_eq!(source_b.previous_frame, Some(projected_b.frame.digest));
        let save = source_save_request(&f);
        let super::super::ReferenceSavePrepareStep::Ready(plan) = f
            .session
            .begin_reference_save_prepare(
                &save,
                f.session.edit_cursor(),
                ProjectSessionSaveHistory::Checkpoint,
            )
            .unwrap()
        else {
            panic!("Save must consume B's exact root after B projection")
        };
        assert_eq!(plan.expected_edit(), f.session.edit_cursor());
        drop(plan);
        assert_eq!(physical_head(&f.session), head);
        assert_eq!(f.session.recovery_synced_seq, 0);
        assert_eq!(
            Body::checked(f.author(f.a).await.bytes.materialize(MAX as usize).unwrap())
                .unwrap()
                .value,
            2
        );
        f.assert_b_unchanged().await;
    });
}

// 独立测试域：码字完整参与标量语义，不是忽略的大padding；原小Delta fixture不变。
const WIDE_PROFILE: &str = "qa.wide_projection.v1";
const WIDE_DOMAIN: &str = "qa.wide_scalar";
const WIDE_WORKING: &str = "qa.wide_scalar_working.v1";
const WIDE_OP: &str = "scalar.set_codeword";
const CODEWORD_BYTES: usize = 3 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WideBody {
    schema: String,
    version: u32,
    owner: AssetId,
    value: u64,
}
impl WideBody {
    fn initial(owner: AssetId) -> Self {
        Self {
            schema: WIDE_DOMAIN.into(),
            version: 1,
            owner,
            value: 0,
        }
    }
    fn checked(bytes: &[u8]) -> Result<Self, ProjectCommandError> {
        if bytes.len() > MAX as usize {
            return Err(bad());
        }
        let body: Self = serde_json::from_slice(bytes).map_err(|_| bad())?;
        if body.schema != WIDE_DOMAIN || body.version != 1 || body.value > 1 {
            return Err(bad());
        }
        Ok(body)
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct WideDelta {
    schema: String,
    version: u32,
    owner: AssetId,
    before: u64,
    after: u64,
    before_code: String,
    after_code: String,
}
fn wide_target(owner: AssetId) -> SemanticRef {
    SemanticRef::document_path(
        WIDE_DOMAIN.parse().unwrap(),
        *owner.as_raw(),
        SemanticPath::new("value").unwrap(),
    )
}
fn wide_diff(owner: AssetId, before: u64, after: u64) -> SemanticDiff {
    SemanticDiff {
        changes: if before == after {
            vec![]
        } else {
            vec![SemanticChange::PropertyChanged {
                target: wide_target(owner),
                property: "scalar.value".parse().unwrap(),
                before: Some(SemanticValue::Integer(before as i64)),
                after: Some(SemanticValue::Integer(after as i64)),
            }]
        },
    }
}
fn checked_wide_delta(
    owner: AssetId,
    value: &serde_json::Value,
) -> Result<WideDelta, ProjectCommandError> {
    let delta: WideDelta = serde_json::from_value(value.clone()).map_err(|_| bad())?;
    let valid = |scalar: u64, code: &str| {
        scalar <= 1
            && code.len() == CODEWORD_BYTES
            && code
                .as_bytes()
                .iter()
                .all(|byte| u64::from(*byte) == scalar)
    };
    if delta.schema != WIDE_WORKING
        || delta.version != 1
        || delta.owner != owner
        || !valid(delta.before, &delta.before_code)
        || !valid(delta.after, &delta.after_code)
    {
        return Err(bad());
    }
    Ok(delta)
}
impl ProjectDomainWorkingState for WideBody {
    fn schema(&self) -> &str {
        WIDE_WORKING
    }
    fn encoded_size_upper_bound(&self) -> usize {
        MAX as usize
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &[]
    }
    fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap()
    }
    fn prepare_action(
        &self,
        owner: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        REDUCER_INVOCATIONS.with(|calls| calls.set(calls.get().checked_add(1).unwrap()));
        if owner != self.owner
            || request.target != wide_target(owner)
            || request.operation.as_str() != WIDE_OP
            || request.expected_revision != Some(revision)
            || request.dry_run
            || request.arguments.len() != 2
        {
            return Err(bad());
        }
        let scalar = |key: &str| match request
            .arguments
            .get(&key.parse::<cell_semantics::SemanticName>().unwrap())
        {
            Some(SemanticValue::Integer(value)) if (0..=1).contains(value) => Ok(*value as u64),
            _ => Err(bad()),
        };
        if scalar("scalar.before")? != self.value {
            return Err(bad());
        }
        let after = scalar("scalar.after")?;
        let delta = WideDelta {
            schema: WIDE_WORKING.into(),
            version: 1,
            owner,
            before: self.value,
            after,
            before_code: std::iter::repeat_n(char::from(self.value as u8), CODEWORD_BYTES)
                .collect(),
            after_code: std::iter::repeat_n(char::from(after as u8), CODEWORD_BYTES).collect(),
        };
        Ok(Some(ProjectDomainDeltaResult {
            delta: serde_json::to_value(delta).unwrap(),
            diff: wide_diff(owner, self.value, after),
            reverse_diff: wide_diff(owner, after, self.value),
        }))
    }
    fn transition(
        &self,
        value: &serde_json::Value,
        reverse: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        let delta = checked_wide_delta(self.owner, value)?;
        let (from, to) = if reverse {
            (delta.after, delta.before)
        } else {
            (delta.before, delta.after)
        };
        if self.value != from {
            return Err(bad());
        }
        Ok(Arc::new(Self {
            value: to,
            ..self.clone()
        }))
    }
}
struct WideDeltaAdapter;
impl ProjectDomainAdapter for WideDeltaAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        WIDE_DOMAIN.parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, owner: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(WideBody::initial(owner).encode())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        WideBody::checked(bytes).map(|_| ())
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(WIDE_WORKING)
    }
    fn open_working_state(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        let body = WideBody::checked(bytes)?;
        if body.owner != owner {
            return Err(bad());
        }
        Ok(Some(Arc::new(body)))
    }
    fn apply_action(
        &self,
        owner: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let body = WideBody::checked(bytes)?;
        let prepared = body
            .prepare_action(owner, revision, request)?
            .ok_or_else(bad)?;
        Ok(ProjectDomainApplyResult {
            bytes: body.transition(&prepared.delta, false)?.encode(),
            diff: prepared.diff,
            reverse_diff: prepared.reverse_diff,
        })
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Some(ProjectDomainPersistenceDescriptor {
            canonical_codec: WIDE_DOMAIN,
            canonical_version: 1,
            working_schema: WIDE_WORKING,
            delta_version: 1,
            operations: &[WIDE_OP],
            max_body_bytes: MAX,
            max_delta_bytes: refs::DATA_BYTES,
            max_paired_diff_bytes: MAX,
        })
    }
    fn canonical_image_bytes(
        &self,
        owner: AssetId,
        bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let body = WideBody::checked(bytes)?;
        if body.owner != owner {
            return Err(bad());
        }
        Ok(body.encode())
    }
    fn validate_persisted_delta(
        &self,
        owner: AssetId,
        schema: &str,
        value: &serde_json::Value,
    ) -> Result<&'static [&'static str], ProjectCommandError> {
        if schema != WIDE_WORKING {
            return Err(bad());
        }
        checked_wide_delta(owner, value)?;
        Ok(&[])
    }
}
struct WideDeltaTemplate;
impl ProjectCreationTemplate for WideDeltaTemplate {
    fn profile_id(&self) -> &'static str {
        WIDE_PROFILE
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        ["A", "B"]
            .into_iter()
            .map(|name| ProjectTemplateAsset {
                kind: AssetKind::Binary,
                path: AssetPath::new(format!("{name}.bin")).unwrap(),
                display_name: name.into(),
            })
            .collect()
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        vec![Arc::new(WideDeltaAdapter)]
    }
    fn create_document(
        &self,
        index: usize,
        owner: AssetId,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if index >= 2 {
            return Err(bad());
        }
        WideDeltaAdapter.create_document(owner)
    }
}

async fn wide_fixture() -> Fixture {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("wide.cell");
    let provider =
        DesktopProjectStoreProvider::with_user_state_root(temp.path().join("user-state"));
    provider
        .register_domain_adapters(vec![Arc::new(WideDeltaAdapter)])
        .unwrap();
    provider
        .register_creation_template(Arc::new(WideDeltaTemplate))
        .unwrap();
    let created = ProjectLifecycleCommands::trusted_local(&provider)
        .execute(ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: "R1b conservative resident projection".into(),
                locator: Some(ProjectLocator::DesktopPath(root.clone())),
            },
            WIDE_PROFILE.into(),
        ))
        .await
        .into_session()
        .expect("real formal lifecycle create");
    let catalog = created.current_catalog().unwrap();
    assert_eq!(catalog.assets.len(), 2);
    let find = |path: &str| {
        catalog
            .assets
            .values()
            .find(|asset| asset.path.as_str() == path)
            .unwrap()
            .id
    };
    let a = find("A.bin");
    let b = find("B.bin");
    assert_ne!(a, b);
    let principal = local_owner_of_our_formal_fixture(&catalog);
    let project = catalog.project_id;
    drop(created);
    drop(provider);
    let workspace = db::ProjectWorkspace::open(&root).unwrap();
    assert_eq!(workspace.manifest().project_id, project);
    let lease = Arc::new(Mutex::new(
        ProjectWriteLease::acquire(workspace.layout(), project).unwrap(),
    ));
    assert_eq!(lease.lock().unwrap().record().project_id, project);
    assert!(lease.lock().unwrap().health_error().is_none());
    let guard = ProjectReferenceWriterGuard::native(lease);
    let storage = FaultFs::new(&root);
    let session = ProjectResourceSession::open_with_domains(
        storage,
        ProjectAccessMode::Writable,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(WideDeltaAdapter)],
        Some(guard),
    )
    .await
    .unwrap();
    let original_b = session
        .read_domain_document(&principal, b)
        .await
        .unwrap()
        .bytes
        .materialize(MAX as usize)
        .unwrap()
        .to_vec();
    Fixture {
        _temp: temp,
        root,
        session,
        principal,
        a,
        b,
        original_b,
    }
}

#[test]
fn conservative_resident_fallback_projects_same_original_candidate_from_empty_pending() {
    pollster::block_on(async {
        use super::super::ReferencePrepareStep;
        let mut f = wide_fixture().await;
        let request = ProjectSessionEditRequest {
            expected: f.session.edit_cursor(),
            command: ProjectCommandRequest {
                command_id: SystemIdGenerator.generate(),
                expected_revision: f.session.revision(),
                principal: f.principal.clone(),
                label: "R1b strict repeated scalar 0 to 1".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::ApplySemanticAction {
                    asset: f.a,
                    request: SemanticActionRequest {
                        request_id: SystemIdGenerator.generate(),
                        target: wide_target(f.a),
                        operation: WIDE_OP.parse().unwrap(),
                        arguments: BTreeMap::from([
                            ("scalar.before".parse().unwrap(), SemanticValue::Integer(0)),
                            ("scalar.after".parse().unwrap(), SemanticValue::Integer(1)),
                        ]),
                        expected_revision: Some(0),
                        dry_run: false,
                    },
                },
            },
        };
        assert!(serde_json::to_vec(&request).unwrap().len() < MAX as usize);
        assert!(reservations(&f.session).is_empty());
        let head = physical_head(&f.session);
        let source = serde_json::to_value(&f.session.state).unwrap();
        let history = f.session.history.clone();
        let step = f.session.reference_prepare_step(&request).unwrap();
        let ReferencePrepareStep::Project { prepared, task } =
            finish_owned_history_steps(&mut f.session, step).await
        else {
            panic!(
                "the real conservative resident rejection must route the original candidate to Project from empty pending"
            )
        };
        let facts = prepared.reference_event_for_test().unwrap().facts.clone();
        let event = prepared.reference_event_for_test().unwrap();
        assert!(event.reservation.is_none());
        let reason = event
            .projection_admission
            .as_ref()
            .expect("retain actual A2 admission reason");
        assert_eq!(reason.code, ProjectErrorCode::BudgetExceeded);
        assert_eq!(reason.message, "ordinary projection retained peak cap");
        let fact_bytes: u64 = facts
            .objects
            .objects
            .values()
            .map(|bytes| bytes.len() as u64)
            .sum();
        assert!(fact_bytes > 32 << 20 && fact_bytes < 64 << 20);
        let delta = facts
            .objects
            .refs
            .values()
            .find(|value| value.role == refs::Role::Delta)
            .unwrap();
        assert!(delta.length > 32 << 20 && delta.length <= 64 << 20);
        eprintln!(
            "R1b real conservative resident fallback: pending=0, fact_bytes={fact_bytes}, delta_bytes={}, reason={reason:?}",
            delta.length
        );
        assert_eq!(facts.command_id, request.command.command_id);
        let entry = facts
            .entry
            .clone()
            .expect("the original real edit retains a nonempty EntryRef");
        let terminal = facts.terminal.clone();
        let original_entry: refs::Entry = refs::read_mixed(
            &f.session.storage,
            &facts.objects,
            &entry,
            facts.project,
            refs::Role::HistoryEntry,
            &mut refs::Budget::cold(),
        )
        .await
        .unwrap();
        let refs::Origin::Single { request: creator } = &original_entry.origin else {
            panic!("original Entry has a creator request")
        };
        let creator: refs::RequestData = refs::read_mixed(
            &f.session.storage,
            &facts.objects,
            creator,
            facts.project,
            refs::Role::Request,
            &mut refs::Budget::cold(),
        )
        .await
        .unwrap();
        let refs::RequestData::Author { value: creator } = creator else {
            panic!("creator is the original author command")
        };
        assert_eq!(creator, request);
        let calls = reducer_invocations();
        let observer = task.clone();
        let initial = observer.probe().unwrap();
        assert!(
            initial.parent.is_none()
                && initial.publication.is_none()
                && initial.projection.is_some()
        );
        assert_eq!(initial.through, facts.sequence);
        assert!(!initial.ready);
        assert_eq!(task.step().unwrap(), refs::ProjectionStep::More);
        let progressed = observer.probe().unwrap();
        assert_eq!(progressed.identity, initial.identity);
        assert!(progressed.steps > initial.steps);
        task.drive().await.unwrap();
        let ready = observer.probe().unwrap();
        assert_eq!(ready.identity, initial.identity);
        assert!(ready.ready);
        assert_eq!(reducer_invocations(), calls);
        assert_eq!(physical_head(&f.session), head);
        assert_eq!(serde_json::to_value(&f.session.state).unwrap(), source);
        assert_same_history(&history, &f.session.history);
        assert!(f.session.reference_cached_edit(&request).is_none());
        assert!(reservations(&f.session).is_empty());
        let ReferencePrepareStep::Ready(prepared) =
            f.session.continue_reference_prepared(prepared).unwrap()
        else {
            panic!(
                "the exact original candidate fits and resumes Ready without new maintenance or prepare"
            )
        };
        let event = prepared.reference_event_for_test().unwrap();
        assert!(Arc::ptr_eq(&event.facts, &facts));
        assert_eq!(event.facts.entry.as_ref(), Some(&entry));
        assert_eq!(event.facts.terminal, terminal);
        assert_eq!(event.facts.command_id, request.command.command_id);
        let exact = event.reservation.as_ref().unwrap();
        assert!(exact.commitment.is_none());
        let projected = exact.projected().unwrap();
        assert!(Arc::ptr_eq(facts.projected.get().unwrap(), &projected));
        assert!(projected.refs.len() <= 513);
        assert!(projected.resident + projected.metadata <= 64 << 20);
        eprintln!(
            "R1b exact original candidate: refs={}, resident={}, metadata={}",
            projected.refs.len(),
            projected.resident,
            projected.metadata
        );
        let result = f.session.apply_prepared_session_edit(prepared).await;
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{result:?}"
        );
        assert_eq!(result.command_id, request.command.command_id);
        assert_eq!(result.from, request.expected);
        assert_eq!(result.to.seq, request.expected.seq + 1);
        assert_eq!(reducer_invocations(), calls);
        assert_eq!(physical_head(&f.session), head);
        assert_eq!(
            f.session.reference_cached_edit(&request),
            Some(result.clone())
        );
        let accepted_entry = f
            .session
            .history
            .next_undo()
            .unwrap()
            .reference_entry()
            .unwrap();
        assert_eq!(accepted_entry.reference, entry);
        assert_eq!(
            accepted_entry.request,
            match original_entry.origin {
                refs::Origin::Single { request } => request,
                _ => unreachable!(),
            }
        );
        assert_eq!(
            WideBody::checked(f.author(f.a).await.bytes.materialize(MAX as usize).unwrap())
                .unwrap()
                .value,
            1
        );
        f.assert_b_unchanged().await;
        let history = f.session.history.clone();
        f.session.flush_recovery().await.unwrap();
        assert_eq!(reducer_invocations(), calls);
        assert_eq!(f.session.recovery_synced_seq, result.to.seq);
        assert_same_history(&history, &f.session.history);
        assert!(reservations(&f.session).is_empty());
        let disk_delta: serde_json::Value = refs::read_mixed(
            &f.session.storage,
            &refs::ObjectBatch::default(),
            delta,
            facts.project,
            refs::Role::Delta,
            &mut refs::Budget::cold(),
        )
        .await
        .unwrap();
        let checked = checked_wide_delta(f.a, &disk_delta).unwrap();
        assert_eq!((checked.before, checked.after), (0, 1));
        drop(checked);
        drop(disk_delta);
        let cold = ProjectResourceSession::open_with_domains(
            FaultFs::new(&f.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(WideDeltaAdapter)],
            None,
        )
        .await
        .unwrap();
        assert_eq!(cold.edit_cursor(), result.to);
        assert_eq!(
            WideBody::checked(
                cold.read_domain_document(&f.principal, f.a)
                    .await
                    .unwrap()
                    .bytes
                    .materialize(MAX as usize)
                    .unwrap()
            )
            .unwrap()
            .value,
            1
        );
        let cold_b = cold.read_domain_document(&f.principal, f.b).await.unwrap();
        assert_eq!(
            cold_b.bytes.materialize(MAX as usize).unwrap(),
            f.original_b.as_slice()
        );
        assert!(!cold_b.dirty);
        assert_eq!(
            cold.history
                .next_undo()
                .unwrap()
                .reference_entry()
                .unwrap()
                .reference,
            entry
        );
        f.assert_b_unchanged().await;
    });
}

#[path = "reference_history_byte_trim_tests.rs"]
mod reference_history_byte_trim_tests;
