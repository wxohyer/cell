//! 实际resource task/capture→read→complete的ACK、权限、身份与witness边界。
use super::*;
use crate::history::reference_maintenance::ReferencePrepareStep;
use crate::history::reference_resource_prepare::{
    ReferenceResourceCompletion, ResourcePreparationOutput, SavedPresentTypedProposal,
};

async fn finish(
    f: &mut Fixture,
    completion: ReferenceResourceCompletion,
) -> ProjectSessionEditResult {
    let original = completion.input.request.clone();
    let calls = reducer_invocations();
    let mut step = f.session.continue_reference_resource(completion).unwrap();
    let plan = loop {
        step = match step {
            ReferencePrepareStep::History { candidate, task } => {
                task.drive().await.unwrap();
                f.session.continue_reference_candidate(candidate).unwrap()
            }
            ReferencePrepareStep::Project { prepared, task } => {
                task.drive().await.unwrap();
                f.session.continue_reference_prepared(prepared).unwrap()
            }
            ReferencePrepareStep::Ready(plan) => break plan,
            ReferencePrepareStep::Maintenance { ticket, prepared } => {
                f.session
                    .validate_reference_maintenance(&ticket, &original)
                    .unwrap();
                f.session.flush_recovery().await.unwrap();
                f.session
                    .validate_reference_maintenance(&ticket, &original)
                    .unwrap();
                f.session
                    .continue_reference_prepared(prepared.expect("continue original candidate"))
                    .unwrap()
            }
            ReferencePrepareStep::Resource { .. } => {
                panic!("completed resource task cannot run the domain factory twice")
            }
        };
        assert_eq!(reducer_invocations(), calls);
    };
    let result = f.session.apply_prepared_session_edit(plan).await;
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{result:?}"
    );
    assert_eq!(result.command_id, original.command.command_id);
    assert_eq!(result.from, original.expected);
    assert_eq!(reducer_invocations(), calls);
    result
}
fn assert_tag(completion: &ReferenceResourceCompletion) {
    let result = completion.result.as_ref().unwrap();
    assert!(
        matches!(result, ResourcePreparationOutput::SavedPresentTyped(_)),
        "SavedPresent must return the explicit RAM-only tag"
    );
    assert!(
        result.witness().is_err(),
        "RAM tag cannot be used as CAS/resource witness"
    );
}
async fn one_pending(f: &mut Fixture) {
    let first = f.request(f.a, 1).await;
    f.accept(&first).await;
}
async fn partial_ack(f: &mut Fixture, through: u64, duplicate: bool) {
    let frozen = f
        .session
        .reference
        .as_ref()
        .unwrap()
        .freeze_flush(
            &f.session.state,
            &f.session.history,
            &f.session.domain_adapters,
            f.session.edit_cursor(),
            Some(through),
        )
        .unwrap()
        .unwrap();
    let repeat = frozen.clone();
    let prepared = crate::session_recovery::SessionRecoverySnapshot::Reference(frozen)
        .prepare()
        .unwrap();
    prepared.persist(&f.session.storage).await.unwrap();
    f.session.ack_recovery_batch(prepared).unwrap();
    if duplicate {
        let repeated = crate::session_recovery::SessionRecoverySnapshot::Reference(repeat)
            .prepare()
            .unwrap();
        f.session.ack_recovery_batch(repeated).unwrap();
    }
    assert_eq!(
        f.session
            .reference
            .as_ref()
            .unwrap()
            .head
            .head
            .root_view
            .last_sequence,
        through
    );
}

#[test]
fn saved_present_typed_survives_real_ack_before_read_and_after_read_without_reprepare() {
    pollster::block_on(async {
        for ack_before_read in [true, false] {
            let mut f = full_fixture().await;
            one_pending(&mut f).await;
            let original = f.request(f.a, 2).await;
            let calls = reducer_invocations();
            let task = f
                .session
                .capture_reference_resource_task(&original)
                .unwrap();
            if ack_before_read {
                f.session.flush_recovery().await.unwrap();
            }
            let completion = task.run(&f.session.storage).await;
            assert_tag(&completion);
            assert_eq!(reducer_invocations(), calls + 1);
            if !ack_before_read {
                f.session.flush_recovery().await.unwrap();
            }
            let result = finish(&mut f, completion).await;
            assert_eq!(result.to.seq, 2);
            assert_eq!(
                Body::checked(f.author(f.a).await.bytes.materialize(MAX as usize).unwrap())
                    .unwrap()
                    .value,
                2
            );
            f.assert_b_unchanged().await;
        }
    });
}
#[test]
fn saved_present_typed_survives_two_real_partial_acks_and_duplicate_ack() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        one_pending(&mut f).await;
        let second = f.request(f.a, 2).await;
        f.accept(&second).await;
        let original = f.request(f.a, 3).await;
        let calls = reducer_invocations();
        let task = f
            .session
            .capture_reference_resource_task(&original)
            .unwrap();
        partial_ack(&mut f, 1, true).await;
        let completion = task.run(&f.session.storage).await;
        assert_tag(&completion);
        assert_eq!(reducer_invocations(), calls + 1);
        partial_ack(&mut f, 2, false).await;
        let result = finish(&mut f, completion).await;
        assert_eq!(result.to.seq, 3);
        assert_eq!(f.session.history_state().undo_len, 3);
        assert_eq!(
            Body::checked(f.author(f.a).await.bytes.materialize(MAX as usize).unwrap())
                .unwrap()
                .value,
            3
        );
    });
}
#[test]
fn saved_present_typed_rechecks_current_edit_grant_and_readonly_without_installing() {
    pollster::block_on(async {
        for readonly in [true, false] {
            let mut f = full_fixture().await;
            let original = f.request(f.a, 1).await;
            let task = f
                .session
                .capture_reference_resource_task(&original)
                .unwrap();
            let completion = task.run(&f.session.storage).await;
            assert_tag(&completion);
            if readonly {
                f.session.access_mode = ProjectAccessMode::ReadOnly;
            } else {
                let scope = db::project_scope(&f.session.state.catalog).unwrap();
                f.session
                    .state
                    .catalog
                    .policies
                    .insert(cell_permission::PolicyRule::new(
                        SystemIdGenerator.generate(),
                        SubjectSelector::Principal(f.principal.principal()),
                        "project.domain.edit".parse().unwrap(),
                        scope,
                        Effect::Deny,
                    ))
                    .unwrap();
            }
            let before = (
                f.session.edit_cursor(),
                f.session.history_state(),
                f.author(f.a)
                    .await
                    .bytes
                    .materialize(MAX as usize)
                    .unwrap()
                    .to_vec(),
            );
            assert!(f.session.continue_reference_resource(completion).is_err());
            assert_eq!(
                before,
                (
                    f.session.edit_cursor(),
                    f.session.history_state(),
                    f.author(f.a)
                        .await
                        .bytes
                        .materialize(MAX as usize)
                        .unwrap()
                        .to_vec()
                )
            );
            assert!(
                !f.session
                    .accepted_edit_ids
                    .contains(&original.command.command_id)
            );
        }
    });
}
#[test]
fn saved_present_typed_rejects_stale_author_and_replaced_registered_adapter() {
    pollster::block_on(async {
        for replace_adapter in [true, false] {
            let mut f = full_fixture().await;
            let original = f.request(f.a, 1).await;
            let task = f
                .session
                .capture_reference_resource_task(&original)
                .unwrap();
            let completion = task.run(&f.session.storage).await;
            assert_tag(&completion);
            if replace_adapter {
                f.session.domain_adapters = vec![Arc::new(FullAdapter)];
            } else {
                let other = f.request(f.a, 7).await;
                f.accept(&other).await;
            }
            let before = (
                f.session.edit_cursor(),
                f.session.history_state(),
                f.author(f.a)
                    .await
                    .bytes
                    .materialize(MAX as usize)
                    .unwrap()
                    .to_vec(),
            );
            assert!(f.session.continue_reference_resource(completion).is_err());
            assert_eq!(
                before,
                (
                    f.session.edit_cursor(),
                    f.session.history_state(),
                    f.author(f.a)
                        .await
                        .bytes
                        .materialize(MAX as usize)
                        .unwrap()
                        .to_vec()
                )
            );
            assert!(
                !f.session
                    .accepted_edit_ids
                    .contains(&original.command.command_id)
            );
        }
    });
}
#[test]
fn saved_present_typed_tag_rejects_each_full_identity_spoof_without_witness_credit() {
    pollster::block_on(async {
        for case in [
            "owner",
            "author",
            "author_image",
            "saved_owner",
            "saved_author_revision",
            "saved_image",
            "saved_revision",
            "saved_time",
            "root",
            "consumed",
        ] {
            let mut f = full_fixture().await;
            let original = f.request(f.a, 1).await;
            let task = f
                .session
                .capture_reference_resource_task(&original)
                .unwrap();
            let mut completion = task.run(&f.session.storage).await;
            assert_tag(&completion);
            let ResourcePreparationOutput::SavedPresentTyped(tag) =
                completion.result.as_mut().unwrap()
            else {
                panic!("tag")
            };
            match case {
                "owner" => tag.owner = f.b,
                "author" => tag.author.revision += 1,
                "author_image" => {
                    tag.author.image = f.session.reference.as_ref().unwrap().owners[&f.b].image
                }
                "saved_owner" => tag.saved.owner = f.b,
                "saved_author_revision" => tag.saved.author_revision += 1,
                "saved_image" => {
                    tag.saved.image = f.session.reference.as_ref().unwrap().owners[&f.b].image
                }
                "saved_revision" => {
                    tag.saved.revision =
                        f.session.reference.as_ref().unwrap().selections[&f.b].revision
                }
                "saved_time" => tag.saved.updated_at += chrono::Duration::seconds(1),
                "root" => tag.root = f.author(f.b).await.bytes.root_identity(),
                "consumed" => {
                    tag.applied.take();
                }
                _ => unreachable!(),
            }
            let before = (f.session.edit_cursor(), f.session.history_state());
            let error = f
                .session
                .continue_reference_resource(completion)
                .err()
                .expect(case);
            assert!(
                error.message.contains("RAM typed"),
                "tag guard must reject {case}: {error:?}"
            );
            assert_eq!((f.session.edit_cursor(), f.session.history_state()), before);
            assert!(
                !f.session
                    .accepted_edit_ids
                    .contains(&original.command.command_id)
            );
        }
    });
}
#[test]
fn absent_typed_keeps_real_witness_and_cannot_be_spoofed_into_saved_present_tag() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let mut create = f.request(f.a, 1).await;
        create.command.command = ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: f.session.state.catalog.project_id,
            },
            name: "unpublished.bin".into(),
            kind: AssetKind::Binary,
        };
        let born = crate::history::reference_resources::reference_create_asset_id(
            create.command.command_id,
        );
        f.accept(&create).await;
        assert!(
            !f.session
                .reference
                .as_ref()
                .unwrap()
                .selections
                .contains_key(&born)
        );
        let original = f.request(born, 1).await;
        let calls = reducer_invocations();
        let task = f
            .session
            .capture_reference_resource_task(&original)
            .unwrap();
        let completion = task.run(&f.session.storage).await;
        assert!(matches!(
            completion.result.as_ref().unwrap(),
            ResourcePreparationOutput::WithWitness(_)
        ));
        assert_eq!(
            reducer_invocations(),
            calls + 1,
            "Absent witness cannot prepare twice"
        );
        finish(&mut f, completion).await;
        f.session.flush_recovery().await.unwrap();
        assert!(matches!(
            persisted_effect(&f).await,
            crate::reference_format::Effect::Domain {
                source: Some(_),
                saved_image_at_creation: None,
                ..
            }
        ));
        {
            let expected_author = f.author(born).await;
            // This fresh ReadOnly session has no prior Images or warm source.
            let cold = full_readonly(&f.root).await.unwrap();
            let actual_author = cold.read_domain_document(&f.principal, born).await.unwrap();
            assert_eq!(
                actual_author.bytes.materialize(MAX as usize).unwrap(),
                expected_author.bytes.materialize(MAX as usize).unwrap(),
                "cold SavedAbsent preserves complete author bytes"
            );
            assert_eq!(actual_author.revision, expected_author.revision);
            assert_eq!(actual_author.dirty, expected_author.dirty);
            assert!(actual_author.dirty, "unpublished author remains unsaved");
            assert_eq!(cold.state.catalog, f.session.state.catalog);
            assert!(cold.state.catalog.assets[&born].current_revision.is_none());
            let runtime = cold.reference.as_ref().unwrap();
            assert!(!runtime.selections.contains_key(&born));
            assert!(!runtime.physical_selections.contains_key(&born));
            assert_eq!(cold.edit_cursor(), f.session.edit_cursor());
            assert_eq!(cold.history_state(), f.session.history_state());
        }
        let next = f.request(born, 2).await;
        let task = f.session.capture_reference_resource_task(&next).unwrap();
        let mut absent = task.run(&f.session.storage).await;
        let saved_request = f.request(f.a, 1).await;
        let saved_task = f
            .session
            .capture_reference_resource_task(&saved_request)
            .unwrap();
        let saved = saved_task.run(&f.session.storage).await;
        let ResourcePreparationOutput::SavedPresentTyped(saved) = saved.result.unwrap() else {
            panic!("saved tag")
        };
        let original_output = std::mem::replace(
            &mut absent.result,
            Err(crate::reference_format::invalid("test moved output")),
        )
        .unwrap();
        let ResourcePreparationOutput::WithWitness(mut witness) = original_output else {
            panic!("absent witness")
        };
        let Some(crate::history::reference_domain_full::PreparedDomainAction::Typed(applied)) =
            witness.domain.take()
        else {
            panic!("one prepared typed result")
        };
        let author = absent.input.owners[&born].clone();
        let mut fake_saved = saved.saved;
        fake_saved.owner = born;
        fake_saved.image = author.image;
        absent.result = Ok(ResourcePreparationOutput::SavedPresentTyped(
            SavedPresentTypedProposal {
                owner: born,
                author,
                saved: fake_saved,
                root: absent.input.source.working_copies[&born]
                    .bytes
                    .root_identity(),
                applied: Some(applied),
                physical: saved.physical,
            },
        ));
        assert!(absent.result.as_ref().unwrap().witness().is_err());
        let before = (f.session.edit_cursor(), f.session.history_state());
        assert!(f.session.continue_reference_resource(absent).is_err());
        assert_eq!((f.session.edit_cursor(), f.session.history_state()), before);
        assert_eq!(
            Body::checked(
                f.author(born)
                    .await
                    .bytes
                    .materialize(MAX as usize)
                    .unwrap()
            )
            .unwrap()
            .value,
            1
        );
    });
}
#[test]
fn saved_present_typed_rejects_unowned_higher_generation_head_and_foreign_lane() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let original = f.request(f.a, 1).await;
        let task = f
            .session
            .capture_reference_resource_task(&original)
            .unwrap();
        let path = f.root.join(crate::publication::PROJECT_HEAD_PATH);
        let bytes = std::fs::read(&path).unwrap();
        let mut changed: crate::reference_format::Head = serde_json::from_slice(&bytes).unwrap();
        changed.storage_generation += 17;
        std::fs::write(&path, serde_json::to_vec(&changed).unwrap()).unwrap();
        let completion = task.run(&f.session.storage).await;
        assert!(
            completion.result.is_err(),
            "same project/higher generation is not an owned physical source"
        );
        std::fs::write(path, bytes).unwrap();
        let task = f
            .session
            .capture_reference_resource_task(&original)
            .unwrap();
        let completion = task.run(&f.session.storage).await;
        assert_tag(&completion);
        let mut other = full_fixture().await;
        assert!(
            other
                .session
                .continue_reference_resource(completion)
                .is_err()
        );
        assert_eq!(other.session.edit_cursor().seq, 0);
        assert_eq!(f.session.edit_cursor().seq, 0);
    });
}
#[test]
fn saved_present_typed_lineage_window_exhaustion_and_unknown_publication_fail_closed() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let original = f.request(f.a, 1).await;
        let task = f
            .session
            .capture_reference_resource_task(&original)
            .unwrap();
        let completion = task.run(&f.session.storage).await;
        assert_tag(&completion);
        // 明确的负门故障注入，不把人工CP冒称自然CP验收。
        for _ in 0..2 {
            f.session.request_reference_maintenance().unwrap();
            f.session.flush_recovery().await.unwrap();
        }
        assert!(
            f.session.continue_reference_resource(completion).is_err(),
            "bounded window cannot truncate and accept"
        );
        assert_eq!(f.session.edit_cursor().seq, 0);
        let mut f = full_fixture().await;
        one_pending(&mut f).await;
        let original = f.request(f.a, 2).await;
        let task = f
            .session
            .capture_reference_resource_task(&original)
            .unwrap();
        let completion = task.run(&f.session.storage).await;
        assert_tag(&completion);
        let prepared = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        f.session.storage.fail(2);
        assert!(prepared.persist(&f.session.storage).await.is_err());
        let before = f.session.edit_cursor();
        assert!(
            f.session.continue_reference_resource(completion).is_err(),
            "Unknown original plan cannot authorize a new command"
        );
        assert_eq!(f.session.edit_cursor(), before);
        assert!(
            !f.session
                .accepted_edit_ids
                .contains(&original.command.command_id)
        );
    });
}

#[test]
fn saved_present_typed_worker_reads_no_cas_and_rejects_head_mutation_inside_io() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let original = f.request(f.a, 1).await;
        let task = f
            .session
            .capture_reference_resource_task(&original)
            .unwrap();
        f.session
            .storage
            .block_cas_reads
            .store(true, Ordering::SeqCst);
        let completion = task.run(&f.session.storage).await;
        f.session
            .storage
            .block_cas_reads
            .store(false, Ordering::SeqCst);
        assert_tag(&completion);
        assert_eq!(
            f.session
                .storage
                .blocked_cas_attempts
                .load(Ordering::SeqCst),
            0
        );
        finish(&mut f, completion).await;
        let next = f.request(f.a, 2).await;
        let task = f.session.capture_reference_resource_task(&next).unwrap();
        let path = f.root.join(crate::publication::PROJECT_HEAD_PATH);
        let prior = std::fs::read(&path).unwrap();
        let mut foreign: crate::reference_format::Head = serde_json::from_slice(&prior).unwrap();
        foreign.storage_generation = 9;
        let bytes = serde_json::to_vec(&foreign).unwrap();
        assert_eq!(
            bytes.len(),
            prior.len(),
            "same-size rogue head must reach exact identity check"
        );
        *f.session.storage.head_during_read.lock().unwrap() = Some(bytes);
        let completion = task.run(&f.session.storage).await;
        std::fs::write(path, prior).unwrap();
        assert!(
            completion.result.is_err(),
            "IO-interval unowned HEAD cannot acquire read source fact"
        );
        assert_eq!(f.session.edit_cursor().seq, 1);
        assert!(
            !f.session
                .accepted_edit_ids
                .contains(&next.command.command_id)
        );
    });
}

#[test]
fn saved_present_observation_rejects_same_project_epoch_ordinal_with_another_lane() {
    pollster::block_on(async {
        let f = full_fixture().await;
        let original = f.request(f.a, 1).await;
        let task = f
            .session
            .capture_reference_resource_task(&original)
            .unwrap();
        let completion = task.run(&f.session.storage).await;
        assert_tag(&completion);
        let readonly = ProjectResourceSession::open_with_domains(
            FaultFs::new(&f.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(FullAdapter)],
            None,
        )
        .await
        .unwrap();
        let runtime = f.session.reference.as_ref().unwrap();
        let other = readonly.reference.as_ref().unwrap();
        let source = runtime.live_source();
        let foreign = other.live_source();
        assert_eq!(source.project(), foreign.project());
        assert_eq!(source.epoch(), foreign.epoch());
        assert_eq!(source.ordinal(), foreign.ordinal());
        assert_eq!(runtime.head.head, other.head.head);
        let ResourcePreparationOutput::SavedPresentTyped(tag) = completion.result.as_ref().unwrap()
        else {
            panic!("tag")
        };
        let before = (readonly.edit_cursor(), readonly.history_state());
        let error = tag.physical.validate(other).unwrap_err();
        assert!(error.message.contains("live source changed"), "{error:?}");
        assert_eq!((readonly.edit_cursor(), readonly.history_state()), before);
        assert_eq!(f.session.edit_cursor().seq, 0);
    });
}
#[test]
fn saved_present_physical_capture_rejects_a_retired_weak_lane_with_files_still_present() {
    pollster::block_on(async {
        let f = full_fixture().await;
        let original = f.request(f.a, 1).await;
        let task = f
            .session
            .capture_reference_resource_task(&original)
            .unwrap();
        let completion = task.run(&f.session.storage).await;
        assert_tag(&completion);
        let capture = completion.input.physical_read.as_ref().unwrap().clone();
        let storage = f.session.storage.clone();
        drop(completion);
        let Fixture {
            _temp,
            root,
            session,
            ..
        } = f;
        drop(session);
        assert!(
            root.join(crate::publication::PROJECT_HEAD_PATH).is_file(),
            "keep fixture storage, reject Weak rather than NotFound"
        );
        let error = capture
            .observe(&storage, &mut crate::reference_format::Budget::hot())
            .await
            .err()
            .expect("retired lane cannot authorize observation");
        assert!(error.message.contains("lane retired"), "{error:?}");
        assert!(root.join(crate::publication::PROJECT_HEAD_PATH).is_file());
        drop(_temp);
    });
}
#[test]
fn saved_present_typed_poisoned_lane_cannot_install_and_preserves_held_author_state() {
    pollster::block_on(async {
        let mut f = full_fixture().await;
        let original = f.request(f.a, 1).await;
        let task = f
            .session
            .capture_reference_resource_task(&original)
            .unwrap();
        let completion = task.run(&f.session.storage).await;
        assert_tag(&completion);
        let lane = f.session.reference.as_ref().unwrap().lane.clone();
        let before = (
            f.session.edit_cursor(),
            f.session.history_state(),
            f.session.state.working_copies[&f.a]
                .bytes
                .materialize(MAX as usize)
                .unwrap()
                .to_vec(),
        );
        let poisoned = std::thread::spawn(move || {
            let _held = lane.lock().unwrap();
            panic!("controlled lane poison fault");
        });
        assert!(poisoned.join().is_err());
        let error = f
            .session
            .continue_reference_resource(completion)
            .err()
            .expect("poisoned lane must fail closed");
        assert!(error.message.contains("poisoned"), "{error:?}");
        // 不通过可能自己被poison拒绝的query重新读；直接核已持有RAM authority。
        assert_eq!(
            (
                f.session.edit_cursor(),
                f.session.history_state(),
                f.session.state.working_copies[&f.a]
                    .bytes
                    .materialize(MAX as usize)
                    .unwrap()
                    .to_vec()
            ),
            before
        );
        assert!(
            !f.session
                .accepted_edit_ids
                .contains(&original.command.command_id)
        );
    });
}
