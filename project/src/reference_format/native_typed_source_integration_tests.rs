//! Real born-unsaved source, not a state DTO or a fabricated native token.
use super::*;

async fn born() -> (Fixture, AssetId, Arc<Calls>) {
    let mut f = Fixture::new().await;
    let calls = Arc::new(Calls::default());
    calls.source_requests.store(true, Ordering::SeqCst);
    f.session.domain_adapters = vec![Arc::new(CountedAdapter {
        reuse: true,
        calls: calls.clone(),
    })];
    let command = ProjectSessionEditRequest {
        expected: f.session.edit_cursor(),
        command: ProjectCommandRequest {
            command_id: SystemIdGenerator.generate(),
            expected_revision: f.session.revision(),
            principal: f.principal.clone(),
            label: "Create ordinary native owner".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: f.session.state.catalog.project_id,
                },
                name: "Born.bin".into(),
                kind: AssetKind::Binary,
            },
        },
    };
    f.accept(&command).await;
    let owner =
        crate::history::reference_resources::reference_create_asset_id(command.command.command_id);
    assert!(
        !f.session
            .reference
            .as_ref()
            .unwrap()
            .selections
            .contains_key(&owner)
    );
    (f, owner, calls)
}

#[test]
fn born_unsaved_native_typed_commands_keep_one_reducer_and_author_history_per_command() {
    pollster::block_on(async {
        let (mut f, owner, calls) = born().await;
        calls.transitions.store(0, Ordering::SeqCst);
        calls.causes.store(0, Ordering::SeqCst);
        let history = f.session.history_state();
        for value in 1..=32 {
            let request = f.request(owner, value).await;
            f.accept(&request).await;
            assert!(
                !f.session
                    .reference
                    .as_ref()
                    .unwrap()
                    .selections
                    .contains_key(&owner)
            );
        }
        assert_eq!(
            calls.transitions.load(Ordering::SeqCst),
            32,
            "no already accepted history is reduced to obtain current memory author"
        );
        assert_eq!(
            calls.causes.load(Ordering::SeqCst),
            32,
            "each new command still runs its own producer"
        );
        assert_eq!(f.session.history_state().undo_len, history.undo_len + 32);
        f.session.flush_recovery().await.unwrap();
        // Publish the real coverage checkpoint, as the existing formal cold
        // fixture does. Keep every author/history endpoint; this is not a
        // synthetic cold state or a reset of any validation budget.
        let cursor = f.session.edit_cursor();
        let retained_history = f.session.history_state();
        f.session.request_reference_maintenance().unwrap();
        let checkpoint = f
            .session
            .freeze_recovery_batch()
            .unwrap()
            .unwrap()
            .prepare()
            .unwrap();
        checkpoint.persist(&f.session.storage).await.unwrap();
        f.session.ack_recovery_batch(checkpoint).unwrap();
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.history_state(), retained_history);
        assert_eq!(
            f.session
                .reference
                .as_ref()
                .unwrap()
                .head
                .head
                .root_view
                .covered_sequence,
            f.session.reference.as_ref().unwrap().sequence
        );
        let expected = f.author(owner).await;
        drop(f.session);
        let opened = ProjectResourceSession::open_with_domains(
            FaultFs::new(&f.root),
            ProjectAccessMode::ReadOnly,
            SystemIdGenerator,
            db::HistoryLimits::default(),
            vec![Arc::new(CountedAdapter {
                reuse: true,
                calls: calls.clone(),
            })],
            None,
        )
        .await
        .unwrap();
        let actual = opened
            .read_domain_document(&f.principal, owner)
            .await
            .unwrap();
        assert_eq!(
            actual.bytes.materialize(MAX as usize).unwrap(),
            expected.bytes.materialize(MAX as usize).unwrap()
        );
        assert!(
            actual.dirty,
            "born-unsaved remains unsaved across a true cold open"
        );
        let runtime = opened.reference.as_ref().unwrap();
        let current = runtime
            .images
            .get(
                &runtime.owners[&owner].image.to_string(),
                &mut refs::Budget::cold(),
            )
            .unwrap()
            .unwrap();
        let image: refs::Image = refs::read_mixed(
            &opened.storage,
            &refs::ObjectBatch::default(),
            current,
            runtime.project,
            refs::Role::Image,
            &mut refs::Budget::cold(),
        )
        .await
        .unwrap();
        let refs::Representation::Delta { delta, .. } = image.representation else {
            panic!("actual unsaved Delta")
        };
        let hex = delta.digest.hex();
        let path = f.root.join(".cell/objects").join(&hex[..2]).join(&hex);
        let bytes = std::fs::read(&path).unwrap();
        let mut corrupt = bytes.clone();
        corrupt[0] ^= 1;
        std::fs::write(&path, corrupt).unwrap();
        drop(opened);
        assert!(
            ProjectResourceSession::open_with_domains(
                FaultFs::new(&f.root),
                ProjectAccessMode::ReadOnly,
                SystemIdGenerator,
                db::HistoryLimits::default(),
                vec![Arc::new(CountedAdapter { reuse: true, calls })],
                None
            )
            .await
            .is_err(),
            "a later cold open never inherits the memory-author source token"
        );
        std::fs::write(path, bytes).unwrap();
    });
}

#[test]
fn native_source_is_independent_of_transition_and_cause_settlement_contracts() {
    pollster::block_on(async {
        let (mut f, owner, calls) = born().await;
        calls.legacy_delta.store(true, Ordering::SeqCst);
        calls.no_retained_validator.store(true, Ordering::SeqCst);
        f.session.domain_adapters = vec![Arc::new(CountedAdapter {
            reuse: false,
            calls: calls.clone(),
        })];
        calls.transitions.store(0, Ordering::SeqCst);
        calls.causes.store(0, Ordering::SeqCst);
        let history = f.session.history_state();
        for value in 1..=16 {
            let request = f.request(owner, value).await;
            let ProjectCommand::ApplySemanticAction {
                request: action, ..
            } = &request.command.command
            else {
                unreachable!()
            };
            let root = f.session.state.working_copies[&owner]
                .bytes
                .working_state()
                .unwrap();
            assert!(root.supports_native_typed_source_validation_for(action));
            assert!(!root.supports_native_typed_cause_settlement_for(action));
            assert!(!root.requires_transition_budget_for(&serde_json::json!({"schema": WORKING})));
            assert!(!f.session.domain_adapters[0].supports_retained_cause_validation());
            assert!(!f.session.domain_adapters[0].supports_same_job_delta_transition_reuse());
            f.accept(&request).await;
        }
        assert_eq!(calls.transitions.load(Ordering::SeqCst), 16);
        assert_eq!(calls.causes.load(Ordering::SeqCst), 16);
        assert_eq!(f.session.history_state().undo_len, history.undo_len + 16);
        assert!(
            !f.session
                .reference
                .as_ref()
                .unwrap()
                .selections
                .contains_key(&owner)
        );
    });
}

#[test]
fn native_source_requires_the_actual_paid_typed_upper() {
    pollster::block_on(async {
        let (mut f, owner, calls) = born().await;
        calls.no_typed_upper.store(true, Ordering::SeqCst);
        calls.causes.store(0, Ordering::SeqCst);
        let request = f.request(owner, 1).await;
        let task = f.session.capture_reference_resource_task(&request).unwrap();
        let completion = task.run(&f.session.storage).await;
        assert!(matches!(
            completion.result.unwrap(),
            crate::history::reference_resource_prepare::ResourcePreparationOutput::WithWitness(_)
        ));
        assert_eq!(calls.causes.load(Ordering::SeqCst), 0);
        assert_eq!(f.session.edit_cursor(), request.expected);
    });
}

#[test]
fn typed_some_without_an_upper_keeps_one_producer_and_the_complete_source_path() {
    pollster::block_on(async {
        let (mut f, owner, calls) = born().await;
        calls.full_supported.store(true, Ordering::SeqCst);
        calls.no_typed_upper.store(true, Ordering::SeqCst);
        calls.causes.store(0, Ordering::SeqCst);
        let history = f.session.history_state();
        let request = f.request(owner, 1).await;
        let task = f.session.capture_reference_resource_task(&request).unwrap();
        let completion = task.run(&f.session.storage).await;
        let output = completion.result.as_ref().unwrap();
        let crate::history::reference_resource_prepare::ResourcePreparationOutput::WithWitness(
            output,
        ) = output
        else {
            panic!("a Typed Some without its paid A keeps the complete original witness")
        };
        assert!(matches!(
            output.domain,
            Some(crate::history::reference_domain_full::PreparedDomainAction::Typed(_))
        ));
        assert_eq!(calls.causes.load(Ordering::SeqCst), 1);
        assert_eq!(f.session.edit_cursor(), request.expected);
        assert_eq!(f.session.history_state(), history);
        let step = f.session.continue_reference_resource(completion).unwrap();
        let step = finish_owned_projection_steps(&mut f.session, step).await;
        let crate::history::ReferencePrepareStep::Ready(prepared) = step else {
            panic!("the original typed candidate must complete without another prepare")
        };
        assert_eq!(calls.causes.load(Ordering::SeqCst), 1);
        assert_eq!(f.session.edit_cursor(), request.expected);
        let accepted = f.session.apply_prepared_session_edit(prepared).await;
        assert_eq!(accepted.status, ProjectSessionEditStatus::AcceptedInSession);
        assert_eq!(accepted.from, request.expected);
        assert_eq!(accepted.to.seq, request.expected.seq + 1);
        assert_eq!(f.session.history_state().undo_len, history.undo_len + 1);
        assert_eq!(calls.causes.load(Ordering::SeqCst), 1);

        // The same A=None/full-supported lane retains its original admission
        // validator. A rejected current request never reaches the producer.
        calls.revoked.store(true, Ordering::SeqCst);
        calls.causes.store(0, Ordering::SeqCst);
        let rejected = f.request(owner, 2).await;
        let history = f.session.history_state();
        let task = f
            .session
            .capture_reference_resource_task(&rejected)
            .unwrap();
        let completion = task.run(&f.session.storage).await;
        let error = match completion.result {
            Err(error) => error,
            Ok(_) => panic!("the original current validator must reject before preparation"),
        };
        assert_eq!(error.code, ProjectErrorCode::PermissionDenied);
        assert_eq!(calls.causes.load(Ordering::SeqCst), 0);
        assert_eq!(f.session.edit_cursor(), rejected.expected);
        assert_eq!(f.session.history_state(), history);
    });
}

#[test]
fn native_source_completion_rejects_same_cursor_root_owner_source_and_rule_substitution() {
    pollster::block_on(async {
        for mode in 0..8 {
            let (mut f, owner, calls) = born().await;
            let request = f.request(owner, 1).await;
            let task = f.session.capture_reference_resource_task(&request).unwrap();
            let mut completion = task.run(&f.session.storage).await;
            let output = completion.result.as_ref().unwrap();
            assert!(matches!(output,crate::history::reference_resource_prepare::ResourcePreparationOutput::BornUnsavedTyped(_)));
            let copy = f.session.state.working_copies[&owner].clone();
            let runtime_owner = f.session.reference.as_ref().unwrap().owners[&owner].clone();
            match mode {
                0 => {
                    // A separately allocated same-byte root is not the actual captured authority.
                    f.session
                        .state
                        .working_copies
                        .get_mut(&owner)
                        .unwrap()
                        .bytes = ProjectDocumentBytes::from_working_state(Arc::new(CountedBody {
                        body: Body::checked(copy.bytes.materialize(MAX as usize).unwrap()).unwrap(),
                        calls: calls.clone(),
                    }));
                }
                1 => {
                    completion.input.owners.get_mut(&owner).unwrap().image =
                        f.session.reference.as_ref().unwrap().owners[&f.a].image
                }
                2 => completion.input.request.expected.seq += 1,
                3 => {
                    completion
                        .input
                        .source
                        .working_copies
                        .get_mut(&owner)
                        .unwrap()
                        .revision += 1
                }
                4 => calls.revoked.store(true, Ordering::SeqCst),
                5 => {
                    f.session
                        .reference
                        .as_mut()
                        .unwrap()
                        .owners
                        .get_mut(&owner)
                        .unwrap()
                        .revision += 1
                }
                6 => calls.source_requests.store(false, Ordering::SeqCst),
                _ => calls.changed_upper.store(true, Ordering::SeqCst),
            }
            assert!(
                f.session
                    .validate_born_unsaved_typed(&mut completion.input, output)
                    .is_err(),
                "mode={mode}"
            );
            assert_eq!(
                f.session.edit_cursor(),
                request.expected,
                "no author operation was installed"
            );
            f.session.state.working_copies.insert(owner, copy);
            f.session
                .reference
                .as_mut()
                .unwrap()
                .owners
                .insert(owner, runtime_owner);
        }
    });
}

#[test]
fn native_source_still_freshly_authenticates_state_saved_table_and_image_metadata() {
    pollster::block_on(async {
        for mode in 0..4 {
            let (mut f, owner, _) = born().await;
            f.session.flush_recovery().await.unwrap();
            let runtime = f.session.reference.as_ref().unwrap();
            let source = runtime.state_root.clone();
            let pending = refs::ObjectBatch::default();
            let header: refs::StateRoot = refs::read_mixed(
                &f.session.storage,
                &pending,
                &source,
                runtime.project,
                refs::Role::StateRoot,
                &mut refs::Budget::cold(),
            )
            .await
            .unwrap();
            let reference = match mode {
                0 => source,
                1 => header.saved.tree.expect("fixture has saved sibling owners"),
                _ => runtime
                    .images
                    .get(
                        &runtime.owners[&owner].image.to_string(),
                        &mut refs::Budget::cold(),
                    )
                    .unwrap()
                    .unwrap()
                    .clone(),
            };
            let hex = reference.digest.hex();
            let path = if mode == 3 {
                f.root.join(crate::publication::PROJECT_HEAD_PATH)
            } else {
                f.root.join(".cell/objects").join(&hex[..2]).join(&hex)
            };
            let original = std::fs::read(&path).unwrap();
            let request = f.request(owner, 1).await;
            let mut corrupt = original.clone();
            corrupt[0] ^= 1;
            std::fs::write(&path, corrupt).unwrap();
            let cursor = f.session.edit_cursor();
            let history = f.session.history_state();
            let result = f.session.accept_in_session(&request).await;
            assert_eq!(
                result.status,
                ProjectSessionEditStatus::Rejected,
                "mode={mode}: {result:?}"
            );
            assert_eq!(f.session.edit_cursor(), cursor);
            assert_eq!(f.session.history_state(), history);
            std::fs::write(path, original).unwrap();
        }
    });
}

#[test]
fn nonempty_archive_keeps_the_original_complete_archive_path() {
    pollster::block_on(async {
        let (mut f, owner, _) = born().await;
        let delete = ProjectSessionEditRequest {
            expected: f.session.edit_cursor(),
            command: ProjectCommandRequest {
                command_id: SystemIdGenerator.generate(),
                expected_revision: f.session.revision(),
                principal: f.principal.clone(),
                label: "Archive saved sibling".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::DeleteEntries {
                    targets: vec![ProjectEntryRef::Asset { id: f.a }],
                },
            },
        };
        f.accept(&delete).await;
        assert!(
            !f.session
                .reference
                .as_ref()
                .unwrap()
                .archive_value
                .entries
                .is_empty()
        );
        let request = f.request(owner, 1).await;
        let task = f.session.capture_reference_resource_task(&request).unwrap();
        let completion = task.run(&f.session.storage).await;
        assert!(matches!(
            completion.result.unwrap(),
            crate::history::reference_resource_prepare::ResourcePreparationOutput::WithWitness(_)
        ));
    });
}

#[test]
fn unselected_requests_and_observer_pressure_keep_the_original_source_path_and_fees() {
    pollster::block_on(async {
        let (mut f, owner, calls) = born().await;
        let request = f.request(owner, 1).await;
        let mut observers = Vec::new();
        let mut observer_budget = refs::Budget::cold();
        for _ in 0..256 {
            observers.push(
                f.session
                    .reference
                    .as_ref()
                    .unwrap()
                    .capture_physical_read(&mut observer_budget)
                    .unwrap(),
            );
        }
        assert!(
            f.session
                .reference
                .as_ref()
                .unwrap()
                .capture_physical_read(&mut refs::Budget::cold())
                .is_err(),
            "the original required observer gate remains strict"
        );

        calls.source_requests.store(false, Ordering::SeqCst);
        let old = f.session.capture_reference_resource_task(&request).unwrap();
        assert!(
            old.input.physical_read.is_none(),
            "unselected requests must not reserve an unused observer"
        );
        let old_allowance = old.preparation_allowance_for_test();
        drop(old);

        f.session.domain_adapters = vec![Arc::new(CountedAdapter {
            reuse: false,
            calls: calls.clone(),
        })];
        let baseline = f.session.capture_reference_resource_task(&request).unwrap();
        assert!(baseline.input.physical_read.is_none());
        assert_eq!(
            old_allowance,
            baseline.preparation_allowance_for_test(),
            "a request selector that opts out incurs no extra native-source capture fee"
        );
        drop(baseline);

        calls.source_requests.store(true, Ordering::SeqCst);
        f.session.domain_adapters = vec![Arc::new(CountedAdapter { reuse: true, calls })];
        let saturated = f.session.capture_reference_resource_task(&request).unwrap();
        assert!(
            saturated.input.physical_read.is_none(),
            "capacity is optional eligibility, not a new rejection"
        );
        assert_eq!(
            old_allowance,
            saturated.preparation_allowance_for_test(),
            "failed optional capacity must not charge or install an unused native proof"
        );
        let completion = saturated.run(&f.session.storage).await;
        assert!(matches!(
            completion.result.unwrap(),
            crate::history::reference_resource_prepare::ResourcePreparationOutput::WithWitness(_)
        ));
        assert_eq!(f.session.edit_cursor(), request.expected);
        drop(observers);
    });
}
