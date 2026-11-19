//! Formal guarded native fixture plus the exact neutral adapter used by Web tests.
use super::*;
use crate::reference_format as r;
#[path = "../tests/support/domain_resource.rs"]
mod neutral;
use super::reference_domain_full_tests::{copy_full_tree, full_tree_hashes, rehash_full_ancestors};
const ARTIFACT: &str = "/Volumes/App/codex/cell-blueprint-storage-700-20261030/core-domain-transaction-20261101/security";
fn command(f: &Fixture, command: ProjectCommand) -> ProjectSessionEditRequest {
    ProjectSessionEditRequest {
        expected: f.session.edit_cursor(),
        command: ProjectCommandRequest {
            command_id: SystemIdGenerator.generate(),
            expected_revision: f.session.revision(),
            principal: f.principal.clone(),
            label: "neutral transaction security".into(),
            merge_key: None,
            dry_run: false,
            command,
        },
    }
}
async fn action(
    f: &Fixture,
    owner: AssetId,
    body: neutral::Body,
    op: &str,
) -> ProjectSessionEditRequest {
    let copy = f.author(owner).await;
    command(
        f,
        ProjectCommand::ApplySemanticAction {
            asset: owner,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: SemanticRef::document_path(
                    neutral::DOMAIN.parse().unwrap(),
                    *owner.as_raw(),
                    SemanticPath::new("body").unwrap(),
                ),
                operation: op.parse().unwrap(),
                arguments: BTreeMap::from([(
                    "body.after".parse().unwrap(),
                    SemanticValue::Text(serde_json::to_string(&body).unwrap()),
                )]),
                expected_revision: Some(copy.revision),
                dry_run: false,
            },
        },
    )
}
async fn fixture() -> (Fixture, AssetId, AssetId, db::AssetRevisionId) {
    fixture_in(std::path::Path::new(ARTIFACT)).await
}
async fn fixture_in(root: &std::path::Path) -> (Fixture, AssetId, AssetId, db::AssetRevisionId) {
    std::fs::create_dir_all(root).unwrap();
    let mut f = Fixture::new_in(Some(root)).await;
    f.session.domain_adapters.push(neutral::adapter());
    for name in ["C.neutral", "D.neutral"] {
        let request = command(
            &f,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: f.session.state.catalog.project_id,
                },
                name: name.into(),
                kind: neutral::kind(),
            },
        );
        f.accept(&request).await;
    }
    let a = f
        .session
        .state
        .catalog
        .assets
        .values()
        .find(|a| a.path.as_str() == "C.neutral")
        .unwrap()
        .id;
    let b = f
        .session
        .state
        .catalog
        .assets
        .values()
        .find(|a| a.path.as_str() == "D.neutral")
        .unwrap()
        .id;
    let request = source_save_request(&f);
    let plan = f
        .session
        .prepare_session_save_with_history(
            &request,
            f.session.edit_cursor(),
            ProjectSessionSaveHistory::Preserve,
        )
        .await
        .unwrap();
    let completed = f
        .session
        .freeze_prepared_session_save(plan)
        .unwrap()
        .publish(&f.session.storage.clone())
        .await;
    let result = f.session.complete_session_save(completed);
    assert_eq!(
        result.command.status,
        ProjectCommandStatus::Applied,
        "{result:?}"
    );
    let revision = f.session.state.catalog.assets[&b].current_revision.unwrap();
    (f, a, b, revision)
}
fn last_effect(f: &Fixture) -> r::Effect {
    f.session
        .history
        .entries_for_backup()
        .0
        .last()
        .unwrap()
        .reference_entry()
        .unwrap()
        .effect
        .clone()
}
fn deny(f: &mut Fixture, owner: AssetId, capability: &str) -> cell_permission::PolicyId {
    let id = SystemIdGenerator.generate();
    f.session
        .state
        .catalog
        .policies
        .insert(cell_permission::PolicyRule::new(
            id,
            SubjectSelector::Principal(f.principal.principal()),
            capability.parse().unwrap(),
            db::asset_scope(&f.session.state.catalog, owner).unwrap(),
            Effect::Deny,
        ))
        .unwrap();
    id
}
async fn reject_unchanged(f: &mut Fixture, request: ProjectSessionEditRequest) {
    let state = f.session.state.clone();
    let cursor = f.session.edit_cursor();
    let history = f.session.history_state();
    let result = f.session.accept_in_session(&request).await;
    assert_ne!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{result:?}"
    );
    assert_eq!(f.session.state, state);
    assert_eq!(f.session.edit_cursor(), cursor);
    assert_eq!(f.session.history_state(), history);
}
#[test]
fn domain_resource_original_identity_permissions_and_typed_isolation() {
    pollster::block_on(async {
        let (mut f, a, b, revision) = fixture().await;
        let bound = neutral::Body {
            owner: a,
            value: 1,
            target: Some((b, revision)),
        };
        // Source reads are authorized before any candidate can be accepted.
        let rule = deny(&mut f, b, "asset.view");
        let request = action(&f, a, bound.clone(), "body.bind").await;
        reject_unchanged(&mut f, request).await;
        f.session.state.catalog.policies.remove(rule).unwrap();
        // Existing action lane needs edit(owner), not view(owner).
        let request = action(&f, a, bound.clone(), "body.bind").await;
        let rule = deny(&mut f, a, "asset.view");
        f.accept(&request).await;
        f.session.state.catalog.policies.remove(rule).unwrap();
        let r::Effect::ResourceTopology {
            allocation,
            source_content,
            output_content,
            before_owners,
            after_owners,
            ..
        } = last_effect(&f)
        else {
            panic!("resource action must use topology")
        };
        assert!(allocation.is_none() && source_content.is_empty() && output_content.is_empty());
        assert_eq!(before_owners.len(), after_owners.len());
        let old = before_owners.iter().find(|o| o.owner == a).unwrap();
        let new = after_owners.iter().find(|o| o.owner == a).unwrap();
        assert_eq!(new.revision, old.revision + 1);
        assert_ne!(new.image, old.image);
        assert!(!new.pinned_content.is_empty());
        let image = new.image;
        let rule = deny(&mut f, b, "asset.view");
        let request = command(&f, ProjectCommand::Undo);
        reject_unchanged(&mut f, request).await;
        f.session.state.catalog.policies.remove(rule).unwrap();
        let request = command(&f, ProjectCommand::Undo);
        f.accept(&request).await;
        let rule = deny(&mut f, b, "asset.view");
        let request = command(&f, ProjectCommand::Redo);
        reject_unchanged(&mut f, request).await;
        f.session.state.catalog.policies.remove(rule).unwrap();
        let request = command(&f, ProjectCommand::Redo);
        f.accept(&request).await;
        assert_eq!(
            f.session.reference.as_ref().unwrap().owners[&a].image,
            image
        );
        let rule = deny(&mut f, a, "project.domain.edit");
        let request = command(&f, ProjectCommand::Undo);
        reject_unchanged(&mut f, request).await;
        f.session.state.catalog.policies.remove(rule).unwrap();
        let base = action(
            &f,
            a,
            neutral::Body {
                value: 2,
                ..bound.clone()
            },
            "body.bind",
        )
        .await;
        for case in ["revision", "dry", "owner", "missing", "kind"] {
            let mut request = base.clone();
            request.command.command_id = SystemIdGenerator.generate();
            let ProjectCommand::ApplySemanticAction {
                request: action, ..
            } = &mut request.command.command
            else {
                unreachable!()
            };
            match case {
                "revision" => action.expected_revision = Some(0),
                "dry" => action.dry_run = true,
                "owner" => action.target = target(f.b),
                "missing" | "kind" => {
                    let target = if case == "missing" {
                        SystemIdGenerator.generate()
                    } else {
                        f.b
                    };
                    let revision = if case == "missing" {
                        SystemIdGenerator.generate()
                    } else {
                        f.session.state.catalog.assets[&f.b]
                            .current_revision
                            .unwrap()
                    };
                    action.arguments.insert(
                        "body.after".parse().unwrap(),
                        SemanticValue::Text(
                            serde_json::to_string(&neutral::Body {
                                owner: a,
                                value: 2,
                                target: Some((target, revision)),
                            })
                            .unwrap(),
                        ),
                    );
                }
                _ => unreachable!(),
            }
            reject_unchanged(&mut f, request).await;
        }
        let request = action(&f, a, neutral::Body { value: 2, ..bound }, "body.scalar").await;
        f.accept(&request).await;
        assert!(
            matches!(last_effect(&f), r::Effect::Domain { .. }),
            "ordinary typed action remains the Domain lane"
        );
    });
}
async fn readonly(root: &std::path::Path) -> Result<Session, ProjectResourceSessionError> {
    ProjectResourceSession::open_with_domains(
        FaultFs::new(root),
        ProjectAccessMode::ReadOnly,
        SystemIdGenerator,
        db::HistoryLimits::default(),
        vec![Arc::new(Adapter), neutral::adapter()],
        None,
    )
    .await
}
#[test]
fn domain_resource_valid_hash_after_body_image_revision_dependencies_and_pins_refuse_cold() {
    pollster::block_on(async {
        let (mut f, a, b, revision) = fixture().await;
        let request = action(
            &f,
            a,
            neutral::Body {
                owner: a,
                value: 1,
                target: Some((b, revision)),
            },
            "body.bind",
        )
        .await;
        f.accept(&request).await;
        f.session.flush_recovery().await.unwrap();
        let head = f.session.reference.as_ref().unwrap().head.head.clone();
        let frame: r::WalFrame = r::read_mixed(
            &f.session.storage,
            &r::ObjectBatch::default(),
            head.root_view.wal_tip.as_ref().unwrap(),
            head.project,
            r::Role::WalFrame,
            &mut r::Budget::cold(),
        )
        .await
        .unwrap();
        let effect = last_effect(&f);
        let r::Effect::ResourceTopology { images, after, .. } = &effect else {
            panic!("actual topology")
        };
        let owner = f.session.reference.as_ref().unwrap().owners[&a].clone();
        let image_ref = images
            .iter()
            .find(|p| p.owner == a && p.image == owner.image)
            .unwrap()
            .reference
            .clone();
        let image: r::Image = r::read_mixed(
            &f.session.storage,
            &r::ObjectBatch::default(),
            &image_ref,
            head.project,
            r::Role::Image,
            &mut r::Budget::cold(),
        )
        .await
        .unwrap();
        let scratch = tempfile::tempdir_in(ARTIFACT).unwrap();
        let baseline = scratch.path().join("baseline.cell");
        copy_full_tree(&f.root, &baseline);
        let cold = readonly(&baseline)
            .await
            .expect("unaltered frozen candidate must cold-open");
        assert_eq!(cold.edit_cursor(), f.session.edit_cursor());
        drop(cold);
        let stable_source_tree = |root: &std::path::Path| {
            full_tree_hashes(root)
                .into_iter()
                .filter(|(path, _)| !path.starts_with(".cell/journal/lease-heartbeats"))
                .collect::<BTreeMap<_, _>>()
        };
        let original = stable_source_tree(&f.root);
        for case in ["body", "image", "revision", "dependencies", "pins"] {
            let altered = scratch.path().join(format!("{case}.cell"));
            copy_full_tree(&f.root, &altered);
            if case == "dependencies" {
                let mut catalog: db::ResourceCatalog = r::read_mixed(
                    &f.session.storage,
                    &r::ObjectBatch::default(),
                    &after.catalog,
                    head.project,
                    r::Role::Catalog,
                    &mut r::Budget::cold(),
                )
                .await
                .unwrap();
                catalog.dependencies.retain(|edge| edge.source != a);
                let bytes = r::encode_object_for_test(&r::Envelope {
                    role: r::Role::Catalog,
                    version: r::VERSION,
                    project: head.project,
                    payload: catalog,
                })
                .unwrap();
                rehash_full_ancestors(&altered, after.catalog.clone(), bytes);
            } else if case == "body" {
                let r::Representation::Full { body, .. } = &image.representation else {
                    panic!("Full")
                };
                let bytes = serde_json::to_vec(&neutral::Body {
                    owner: a,
                    value: 999,
                    target: Some((b, revision)),
                })
                .unwrap();
                rehash_full_ancestors(&altered, body.clone(), bytes);
            } else {
                let mut changed = image.clone();
                match case {
                    "image" => changed.id = SystemIdGenerator.generate(),
                    "revision" => changed.author_revision += 1,
                    "pins" => changed.pinned_content.clear(),
                    _ => unreachable!(),
                }
                let bytes = r::encode_object_for_test(&r::Envelope {
                    role: r::Role::Image,
                    version: r::VERSION,
                    project: head.project,
                    payload: changed,
                })
                .unwrap();
                rehash_full_ancestors(&altered, image_ref.clone(), bytes);
            }
            let before = full_tree_hashes(&altered);
            let result = readonly(&altered).await;
            println!(
                "neutral_valid_hash_tamper={case} error={:?}",
                result.as_ref().err()
            );
            assert!(
                result.is_err(),
                "tampered {case} must not install a Session"
            );
            assert_eq!(full_tree_hashes(&altered), before);
        }
        assert_eq!(stable_source_tree(&f.root), original);
        assert_eq!(f.author(a).await.revision, owner.revision);
        assert!(frame.new_objects.iter().any(|r| r.role == r::Role::Effect));
    });
}

#[test]
fn domain_resource_save_n_tail_m_and_original_unknown_recovery_preserve_author() {
    pollster::block_on(async {
        // Save N and an accepted topology M retain separate author and Saved roots.
        let (mut f, a, b, revision) = fixture().await;
        let request = action(
            &f,
            a,
            neutral::Body {
                owner: a,
                value: 1,
                target: Some((b, revision)),
            },
            "body.bind",
        )
        .await;
        f.accept(&request).await;
        let n = f.session.edit_cursor();
        let request = source_save_request(&f);
        let plan = f
            .session
            .prepare_session_save_with_history(&request, n, ProjectSessionSaveHistory::Preserve)
            .await
            .unwrap();
        let frozen = f.session.freeze_prepared_session_save(plan).unwrap();
        let tail = action(
            &f,
            a,
            neutral::Body {
                owner: a,
                value: 2,
                target: None,
            },
            "body.bind",
        )
        .await;
        f.accept(&tail).await;
        let m = f.session.edit_cursor();
        let author = f.session.state.clone();
        let owners = f.session.reference.as_ref().unwrap().owners.clone();
        let completed = frozen.publish(&f.session.storage.clone()).await;
        let saved = f.session.complete_session_save(completed);
        assert_eq!(
            saved.command.status,
            ProjectCommandStatus::Applied,
            "{saved:?}"
        );
        assert_eq!(saved.saved_through, n);
        assert_eq!(f.session.edit_cursor(), m);
        assert_eq!(
            f.session.state.working_copies[&a].bytes,
            author.working_copies[&a].bytes
        );
        assert_eq!(f.session.reference.as_ref().unwrap().owners, owners);
        assert!(f.session.state.working_copies[&a].dirty);
        f.session.flush_recovery().await.unwrap();
        let cold = readonly(&f.root).await.unwrap();
        assert_eq!(cold.edit_cursor(), m);
        assert_eq!(
            cold.state.working_copies[&a].bytes,
            f.session.state.working_copies[&a].bytes
        );
        let saved = cold
            .read_saved_author_document(
                &f.principal,
                &ProjectSavedAuthorDocumentRequest {
                    project: cold.state.catalog.project_id,
                    asset: a,
                    revision: cold.reference.as_ref().unwrap().selections[&a].revision,
                    expected_project_revision: cold.revision(),
                    max_bytes: 65536,
                },
                &OperationContext::default(),
            )
            .await
            .unwrap();
        let saved: neutral::Body = serde_json::from_slice(&saved.bytes).unwrap();
        assert_eq!(saved.target, Some((b, revision)));
        assert_eq!(saved.value, 1);
        drop(cold);
        // Both real IO uncertainties resume the same prepared prefix, never a new author command.
        for fault in [1, 2] {
            let (mut f, a, b, revision) = fixture().await;
            let first = action(
                &f,
                a,
                neutral::Body {
                    owner: a,
                    value: 1,
                    target: Some((b, revision)),
                },
                "body.bind",
            )
            .await;
            f.accept(&first).await;
            let n = f.session.edit_cursor();
            let prepared = f
                .session
                .freeze_recovery_batch()
                .unwrap()
                .unwrap()
                .prepare()
                .unwrap();
            let tail = action(
                &f,
                a,
                neutral::Body {
                    owner: a,
                    value: 2,
                    target: None,
                },
                "body.bind",
            )
            .await;
            f.accept(&tail).await;
            let m = f.session.edit_cursor();
            let author = f.session.state.clone();
            let history = f.session.history.clone();
            let tickets = reservations(&f.session);
            f.session.storage.fail(fault);
            let result = prepared.persist(&f.session.storage).await;
            assert!(result.is_err(), "actual HEAD fault {fault} must be Unknown");
            assert_eq!(f.session.state, author);
            assert_eq!(f.session.edit_cursor(), m);
            assert_same_history(&f.session.history, &history);
            assert_same_tickets(&reservations(&f.session), &tickets);
            f.session.storage.fail(0);
            prepared.persist(&f.session.storage).await.unwrap();
            assert_eq!(f.session.ack_recovery_batch(prepared).unwrap(), n.seq);
            assert_eq!(f.session.state, author);
            assert_eq!(f.session.edit_cursor(), m);
            assert_same_history(&f.session.history, &history);
            assert_eq!(f.session.edit_receipts[&first.command.command_id].0, first);
            assert_eq!(f.session.edit_receipts[&tail.command.command_id].0, tail);
            assert_eq!(f.session.flush_recovery().await.unwrap(), m.seq);
            let cold = readonly(&f.root).await.unwrap();
            assert_eq!(cold.edit_cursor(), m);
            assert_eq!(
                cold.state.working_copies[&a].bytes,
                f.session.state.working_copies[&a].bytes
            );
        }
    });
}

#[test]
fn prepared_canonical_resource_receipt_binds_original_task_and_exact_body() {
    pollster::block_on(async {
        let root = std::path::Path::new(
            "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-g2-20261101/qa/canonical-receipt-security",
        );
        for field in [
            "project",
            "cid",
            "cursor",
            "change",
            "owner",
            "before_root",
            "before_revision",
            "after_revision",
            "codec",
            "digest",
            "length",
            "body",
        ] {
            let (mut f, a, b, revision) = fixture_in(root).await;
            let request = action(
                &f,
                a,
                neutral::Body {
                    owner: a,
                    value: 2,
                    target: Some((b, revision)),
                },
                "body.bind",
            )
            .await;
            let task = f.session.capture_reference_resource_task(&request).unwrap();
            let mut completion = task.run(&f.session.storage).await;
            let output=match completion.result.as_mut().unwrap() {
                crate::history::reference_resource_prepare::ResourcePreparationOutput::WithWitness(output)=>output,
                _=>panic!("neutral resource action must have its original witness"),
            };
            output
                .prepared_canonical
                .as_mut()
                .expect("only resource prepare seals canonical receipt")
                .corrupt_for_test(field);
            let before = f.session.state.clone();
            let cursor = f.session.edit_cursor();
            let history = f.session.history_state();
            assert!(
                f.session.continue_reference_resource(completion).is_err(),
                "tampered receipt accepted: {field}"
            );
            assert_eq!(
                f.session.state, before,
                "author mutation before receipt rejection: {field}"
            );
            assert_eq!(f.session.edit_cursor(), cursor);
            assert_eq!(f.session.history_state(), history);
            println!(
                "PREPARED_CANONICAL_REJECT field={field} unchanged_author_cursor_history=true"
            );
        }
    });
}
