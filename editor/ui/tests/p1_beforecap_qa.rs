//! Independent cross-layer migration/recovery fixture using the real UI adapter.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use cell_storage::{DesktopFsStorage, StorageScheme};
use std::{collections::BTreeMap, sync::Arc};
use ui_editor::{UiProjectAdapter, widget_ref};
type Session = ProjectResourceSession<DesktopFsStorage, SequenceIdGenerator>;
fn storage(root: &std::path::Path) -> DesktopFsStorage {
    DesktopFsStorage::builder()
        .mount(StorageScheme::Project, root)
        .build()
        .unwrap()
}
fn submit_request(
    session: &Session,
    principal: &PrincipalContext,
    command: ProjectCommand,
) -> ProjectSessionEditRequest {
    ProjectSessionEditRequest {
        expected: session.edit_cursor(),
        command: ProjectCommandRequest {
            command_id: cell_id::SystemIdGenerator.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "Independent P1 session".into(),
            merge_key: None,
            dry_run: false,
            command,
        },
    }
}
async fn accept(session: &mut Session, principal: &PrincipalContext, command: ProjectCommand) {
    let request = submit_request(session, principal, command);
    let result = session.accept_in_session(&request).await;
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
}
fn action(
    session: &Session,
    asset: db::AssetId,
    target: cell_semantics::SemanticRef,
    operation: &str,
    args: BTreeMap<cell_semantics::SemanticName, SemanticValue>,
) -> ProjectCommand {
    ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target,
            operation: operation.parse().unwrap(),
            arguments: args,
            expected_revision: Some(session.state().working_copies[&asset].revision),
            dry_run: false,
        },
    }
}
#[test]
fn new_ui_property_in_live_recovery_history_seed_and_object_is_rejected_before_migration_intent() {
    beforecap_fixture(false);
}
#[test]
#[ignore = "requires CELL_P1_QA_UI_FILE isolated real Plot host"]
fn plot_wrapper_in_live_recovery_history_seed_and_object_is_rejected_before_migration_intent() {
    beforecap_fixture(true);
}
fn beforecap_fixture(plot: bool) {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(983_100_000);
        let project = ids.generate();
        let asset = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let root = std::path::PathBuf::from(format!(
            "/Volumes/App/codex/cell-large-document-p1/fixtures/beforecap-recovery-{}.cell",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        db::ProjectWorkspace::create(
            &root,
            db::ProjectManifest::new(project, "Legacy recovery QA"),
        )
        .unwrap();
        let adapter = Arc::new(UiProjectAdapter::new());
        let mut doc = if plot {
            let path = std::path::PathBuf::from(std::env::var("CELL_P1_QA_UI_FILE").unwrap())
                .canonicalize()
                .unwrap();
            assert!(path.starts_with("/Volumes/App/codex/cell-large-document-p1"));
            let doc = adapter
                .decode_layout(&std::fs::read(path).unwrap())
                .unwrap();
            assert!(!doc.plot_curves.is_empty(), "must use real Plot host");
            doc
        } else {
            adapter
                .decode_layout(&adapter.create_layout_document(asset).unwrap())
                .unwrap()
        };
        let registry = eui::declarative::WidgetFactoryRegistry::default();
        let label = if plot {
            doc.root
        } else {
            doc.add_node(
                doc.root,
                0,
                ui_editor::layout_document::UiLayoutNode::new("Label"),
                doc.default_slot(doc.root, &registry).unwrap(),
                &registry,
                ui_editor::layout_document::LayoutBudget::default(),
            )
            .unwrap()
        };
        if !plot {
            doc.attachment = Some(blueprint_definition::BehaviorAttachment::from_inline(
                ids.generate(),
                blueprint_editor::behavior::deterministic_initial_behavior(*asset.as_raw()),
            ));
        }
        let node = ids.generate();
        let definition = doc
            .attachment
            .as_mut()
            .unwrap()
            .inline_definition_mut()
            .unwrap();
        definition.graphs[0].data.push_node(
            blueprint_editor::NodeData::new(node, blueprint_editor::NodeTemplate::Float),
            [0., 0.],
        );
        let graph = blueprint_editor::GraphTarget::Definition {
            definition: definition.id,
            graph: definition.graphs[0].id,
        };
        let original = adapter.encode_layout(&doc).unwrap();
        let mut catalog = db::ResourceCatalog::new(project, "Legacy recovery QA");
        let scope = db::project_scope(&catalog).unwrap();
        for capability in [
            "project.view",
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind: db::AssetKind::Custom("ui".into()),
                path: db::AssetPath::new("UI/Main.eui").unwrap(),
                display_name: "Main".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: adapter.domain().to_string(),
                revision: 0,
                dirty: true,
                bytes: original.clone().into(),
            },
        );
        let mut session = Session::create(
            storage(&root),
            state,
            ProjectAccessMode::Writable,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        session.register_domain_adapter(adapter.clone()).unwrap();
        let moved = action(
            &session,
            asset,
            blueprint_editor::node_semantic_ref(asset.into_raw(), graph, node),
            "blueprint.node_move",
            BTreeMap::from([
                (
                    "blueprint.position_x".parse().unwrap(),
                    SemanticValue::Number(64.),
                ),
                (
                    "blueprint.position_y".parse().unwrap(),
                    SemanticValue::Number(20.),
                ),
            ]),
        );
        accept(&mut session, &principal, moved).await;
        // Inline owning-root metadata is the registered complete byte fallback.
        let renamed = action(
            &session,
            asset,
            widget_ref(asset, doc.root),
            "ui.property_set",
            BTreeMap::from([
                (
                    "ui.property_name".parse().unwrap(),
                    SemanticValue::Text("name".into()),
                ),
                (
                    "ui.property_value".parse().unwrap(),
                    SemanticValue::Text("legacy_root".into()),
                ),
            ]),
        );
        accept(&mut session, &principal, renamed).await;
        let accepted = session.state().working_copies[&asset]
            .bytes
            .as_ref()
            .clone();
        let cursor = session.edit_cursor();
        assert_eq!(session.flush_recovery().await.unwrap(), cursor.seq);
        drop(session);

        use cell_project::session_recovery::{
            RecoveryHistoryEffect, RecoveryHistorySeed, RecoveryLog, RecoveryObjectFrame,
        };
        let domains = ProjectMigrationDomainRegistry::new(vec![
            adapter.clone(),
            Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
            Arc::new(blueprint_editor::BlueprintLibraryProjectAdapter::new()),
        ])
        .unwrap();
        // Positive control: the exact real legacy Session output is admissible with real codecs.
        plan_desktop_format_migration_with_domains(&root, ids.generate(), &domains)
            .await
            .unwrap();
        let files = snapshot(&root);
        let (relative, bytes) = files
            .iter()
            .find(|(path, _)| path.extension().is_some_and(|ext| ext == "rec"))
            .expect("real Session must flush a recovery segment");
        let baseline = RecoveryLog::decode(bytes).unwrap().log;
        assert!(!baseline.frames.is_empty());

        // A valid old-capability byte fallback may still rebuild an invalid UI body.
        // Keep its real source metadata and splice CRCs coherent, so only domain validation rejects it.
        let mut corrupt_log = baseline.clone();
        let fallback = corrupt_log
            .frames
            .iter_mut()
            .find(|frame| !frame.copies.is_empty())
            .expect("real root rename must produce a byte fallback");
        let initial_body = adapter
            .open_working_state(asset, &original)
            .unwrap()
            .unwrap();
        let before = match &baseline.frames[0].operations[0] {
            ProjectResourceOperation::ApplyDomainDelta {
                asset: target,
                before,
                after,
                delta,
                reversed,
                ..
            } => {
                assert_eq!(*target, asset);
                assert_eq!(before.revision, 0);
                let moved = initial_body.transition(delta, *reversed).unwrap();
                ProjectWorkingCopy {
                    domain: after.domain.clone(),
                    revision: after.revision,
                    dirty: after.dirty,
                    bytes: moved.encode().into(),
                }
            }
            other => panic!("real first frame must contain the old typed move, got {other:?}"),
        };
        assert_eq!(fallback.copies.len(), 1);
        assert_eq!(fallback.copies[0].asset, asset);
        let mut after = fallback.copies[0].apply(Some(&before)).unwrap().unwrap();
        assert_eq!(
            after.bytes.as_slice(),
            accepted.as_slice(),
            "real fallback must reproduce the Session accepted bytes"
        );
        let mut invalid: serde_json::Value =
            serde_json::from_slice(after.bytes.as_slice()).unwrap();
        invalid["schema_id"] = serde_json::Value::String("qa.invalid.ui".into());
        let invalid = serde_json::to_vec_pretty(&invalid).unwrap();
        let expected_domain_error = adapter
            .validate_document(&invalid)
            .expect_err("invalid schema must be rejected by the real adapter")
            .to_string();
        after.bytes = invalid.into();
        fallback.copies = vec![
            cell_project::session_recovery::RecoveryCopyPatch::between(
                asset,
                Some(&before),
                Some(&after),
            )
            .unwrap(),
        ];
        assert_eq!(
            fallback.copies[0].apply(Some(&before)).unwrap().unwrap(),
            after
        );
        let raw = serde_json::to_vec(fallback).unwrap();
        let hash = db::BlobId::for_bytes(&raw);
        let object_path = root.join(".cell/publication/objects").join(hash.hex());
        std::fs::write(
            &object_path,
            db::publication_object_codec::encode(&raw).unwrap(),
        )
        .unwrap();
        let objects = match fallback.history.as_ref().unwrap() {
            RecoveryHistoryEffect::Execute { entry } => entry.objects.clone(),
            _ => unreachable!(),
        };
        assert!(
            fallback
                .operations
                .iter()
                .all(|op| !matches!(op, ProjectResourceOperation::SetRevisionRecord { .. }))
        );
        fallback.copies.clear();
        fallback.operations.clear();
        fallback.history = None;
        fallback.history_seed = None;
        fallback.object_payload = Some(RecoveryObjectFrame {
            blob: hash,
            len: raw.len() as u64,
            objects,
        });
        // Prove CAS envelope/hash/codec are coherent before exercising migration admission.
        let payload = fallback.object_payload.as_ref().unwrap();
        let decoded = read_cas(&root, payload.blob);
        assert_eq!(decoded, raw);
        assert_eq!(decoded.len() as u64, payload.len);
        assert_eq!(db::BlobId::for_bytes(&decoded), payload.blob);
        let materialized: cell_project::session_recovery::RecoveryFrame =
            serde_json::from_slice(&decoded).unwrap();
        assert_eq!(materialized.seq, fallback.seq);
        assert_eq!(materialized.command_id, fallback.command_id);
        assert!(materialized.object_payload.is_none());
        assert!(materialized.history_seed.is_none());
        let roots = match materialized.history.as_ref().unwrap() {
            RecoveryHistoryEffect::Execute { entry } => {
                assert!(
                    entry
                        .operations
                        .iter()
                        .chain(materialized.operations.iter())
                        .all(|operation| !matches!(
                            operation,
                            ProjectResourceOperation::SetRevisionRecord { .. }
                        ))
                );
                entry.objects.clone()
            }
            _ => unreachable!(),
        };
        assert_eq!(roots, payload.objects);
        std::fs::write(root.join(relative), encode_log(&corrupt_log)).unwrap();
        let corrupt_before = snapshot(&root);
        let error = plan_desktop_format_migration_with_domains(&root, ids.generate(), &domains)
            .await
            .expect_err("replayed invalid UI must fail before intent");
        assert!(
            error.to_string().contains(&expected_domain_error),
            "must reach the actual adapter's invalid-schema diagnostic {expected_domain_error:?}: {error}"
        );
        assert!(
            !error.to_string().contains("original project capabilities"),
            "byte fallback must fail domain validation, not new delta capability admission: {error}"
        );
        assert_eq!(
            snapshot(&root),
            corrupt_before,
            "invalid recovered body must not mutate bytes or write intent"
        );
        std::fs::write(root.join(relative), bytes).unwrap();
        plan_desktop_format_migration_with_domains(&root, ids.generate(), &domains)
            .await
            .unwrap();
        let original_frame = baseline.frames[0].clone();
        let old_record = match original_frame.history.as_ref().unwrap() {
            RecoveryHistoryEffect::Execute { entry } => entry.clone(),
            other => panic!("expected real old-move Execute record, got {other:?}"),
        };
        assert!(
            original_frame
                .operations
                .iter()
                .any(|op| matches!(op, ProjectResourceOperation::ApplyDomainDelta { .. }))
        );
        let body = adapter
            .open_working_state(asset, &original)
            .unwrap()
            .unwrap();
        let property_request = SemanticActionRequest {
            request_id: ids.generate(),
            target: widget_ref(asset, label),
            operation: "ui.property_set".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    "ui.property_name".parse().unwrap(),
                    SemanticValue::Text("text".into()),
                ),
                (
                    "ui.property_value".parse().unwrap(),
                    SemanticValue::Text("before-capability".into()),
                ),
            ]),
            expected_revision: Some(0),
            dry_run: false,
        };
        let property_request = if plot {
            SemanticActionRequest {
                request_id: ids.generate(),
                target: blueprint_editor::node_semantic_ref(asset.into_raw(), graph, node),
                operation: "blueprint.property_set".parse().unwrap(),
                arguments: BTreeMap::from([
                    (
                        "blueprint.property_name".parse().unwrap(),
                        SemanticValue::Text("blueprint.title".into()),
                    ),
                    (
                        "blueprint.property_value".parse().unwrap(),
                        SemanticValue::Text("beforecap Plot wrapper".into()),
                    ),
                ]),
                expected_revision: Some(0),
                dry_run: false,
            }
        } else {
            property_request
        };
        let edit = body
            .prepare_action(asset, 0, &property_request)
            .unwrap()
            .unwrap();
        assert!(
            !adapter
                .validate_persisted_delta(asset, body.schema(), &edit.delta)
                .unwrap()
                .is_empty(),
            "counterexample must require an explicit new capability"
        );
        let next = body.transition(&edit.delta, false).unwrap();
        assert_ne!(
            next.encode(),
            original,
            "counterexample must be a real legal UI edit"
        );
        let mut operation = original_frame
            .operations
            .iter()
            .find(|op| matches!(op, ProjectResourceOperation::ApplyDomainDelta { .. }))
            .unwrap()
            .clone();
        if let ProjectResourceOperation::ApplyDomainDelta { schema, delta, .. } = &mut operation {
            *schema = body.schema().to_owned();
            *delta = edit.delta.clone();
        }
        let mut record = old_record.clone();
        record.operations = vec![operation.clone()];
        for change in &mut record.forward_changes {
            if let ProjectChange::Semantic { diff, .. } = change {
                *diff = edit.diff.clone();
            }
        }
        for change in &mut record.reverse_changes {
            if let ProjectChange::Semantic { diff, .. } = change {
                *diff = edit.reverse_diff.clone();
            }
        }

        // Exercise the actual Head -> Session -> retained_author CAS chain separately
        // from sidecar history records. Start with a legal old-record positive control.
        let publisher = cell_project::publication::ProjectPublisher::new(storage(&root));
        let head = publisher.head().await.unwrap().unwrap();
        let head_bytes = std::fs::read(root.join(".cell/HEAD.json")).unwrap();
        let session_bytes = read_cas(&root, head.session_hash);
        let session_record: serde_json::Value = serde_json::from_slice(&session_bytes).unwrap();
        let catalog: serde_json::Value =
            serde_json::from_slice(&read_cas(&root, head.catalog_hash)).unwrap();
        for (name, retained_record) in [
            ("old-retained-positive", &old_record),
            ("new-head-retained-negative", &record),
        ] {
            let retained = serde_json::json!({
                "catalog": catalog, "record": session_record,
                "session": baseline.header.session, "seq": cursor.seq, "saved_through": 0,
                "undo": [retained_record], "redo": [], "accepted_ids": [],
            });
            let retained_bytes = serde_json::to_vec(&retained).unwrap();
            let retained_hash = write_cas(&root, &retained_bytes);
            let mut outer = session_record.clone();
            outer["retained_author"] = serde_json::json!({"blob": retained_hash, "len": retained_bytes.len(), "session": baseline.header.session, "seq": cursor.seq});
            let outer_bytes = serde_json::to_vec(&outer).unwrap();
            let mut changed_head = head.clone();
            changed_head.session_hash = write_cas(&root, &outer_bytes);
            std::fs::write(
                root.join(".cell/HEAD.json"),
                serde_json::to_vec_pretty(&changed_head).unwrap(),
            )
            .unwrap();
            let before = snapshot(&root);
            let result =
                plan_desktop_format_migration_with_domains(&root, ids.generate(), &domains).await;
            if name == "old-retained-positive" {
                result.unwrap();
            } else {
                let error = result
                    .expect_err("actual Head retained history must reject new effect under v1");
                assert!(
                    error.to_string().contains("original project capabilities"),
                    "{name}: {error}"
                );
            }
            assert_eq!(
                snapshot(&root),
                before,
                "{name}: planning must preserve all files"
            );
            std::fs::write(root.join(".cell/HEAD.json"), &head_bytes).unwrap();
        }
        for placement in ["live", "retained", "first_frame_seed", "object_payload"] {
            let mut log = baseline.clone();
            match placement {
                "live" => {
                    log.frames[0].operations = vec![operation.clone()];
                }
                "retained" => {
                    log.frames[0].history = Some(RecoveryHistoryEffect::Execute {
                        entry: record.clone(),
                    });
                }
                "first_frame_seed" => {
                    log.frames[0].history_seed = Some(RecoveryHistorySeed {
                        undo: vec![],
                        redo: vec![record.clone()],
                    });
                }
                "object_payload" => {
                    let mut inner = original_frame.clone();
                    inner.history = Some(RecoveryHistoryEffect::Execute {
                        entry: record.clone(),
                    });
                    // The real old move record has no revision-object operations; its object map is complete.
                    assert!(inner.operations.iter().chain(record.operations.iter()).all(
                        |op| !matches!(op, ProjectResourceOperation::SetRevisionRecord { .. })
                    ));
                    let raw = serde_json::to_vec(&inner).unwrap();
                    let hash = db::BlobId::for_bytes(&raw);
                    let object = root.join(".cell/publication/objects").join(hash.hex());
                    std::fs::create_dir_all(object.parent().unwrap()).unwrap();
                    std::fs::write(&object, db::publication_object_codec::encode(&raw).unwrap())
                        .unwrap();
                    let wrapper = &mut log.frames[0];
                    wrapper.copies.clear();
                    wrapper.operations.clear();
                    wrapper.history = None;
                    wrapper.history_seed = None;
                    wrapper.object_payload = Some(RecoveryObjectFrame {
                        blob: hash,
                        len: raw.len() as u64,
                        objects: record.objects.clone(),
                    });
                }
                _ => unreachable!(),
            }
            std::fs::write(root.join(relative), encode_log(&log)).unwrap();
            let before = snapshot(&root);
            let error = plan_desktop_format_migration_with_domains(&root, ids.generate(), &domains)
                .await
                .expect_err(placement);
            assert!(
                error.to_string().contains("original project capabilities"),
                "{placement}: {error}"
            );
            assert_eq!(
                snapshot(&root),
                before,
                "{placement}: rejected planning must not write intent or mutate any bytes"
            );
            std::fs::write(root.join(relative), bytes).unwrap();
        }
        // Restore also checks the unchanged v1 capability set, before accepting the injected live delta.
        let mut log = baseline;
        log.frames[0].operations = vec![operation];
        log.frames[0].history = Some(RecoveryHistoryEffect::Execute { entry: record });
        std::fs::write(root.join(relative), encode_log(&log)).unwrap();
        let mut reopened = Session::open(
            storage(&root),
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        reopened.register_domain_adapter(adapter).unwrap();
        let candidates = reopened.recovery_candidates().await.unwrap();
        let candidate = candidates
            .iter()
            .find(|candidate| {
                candidate.base_matches_current_head && candidate.last_seq == cursor.seq
            })
            .unwrap();
        let before_state = reopened.state().clone();
        assert!(
            reopened
                .restore_recovery_segments(&principal, &candidate.paths)
                .await
                .is_err()
        );
        assert_eq!(reopened.state(), &before_state);
        assert_eq!(snapshot(&root).get(relative), Some(&encode_log(&log)));
        let _ = accepted;
    });
}
fn snapshot(root: &std::path::Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
    fn walk(
        root: &std::path::Path,
        at: &std::path::Path,
        files: &mut BTreeMap<std::path::PathBuf, Vec<u8>>,
    ) {
        for entry in std::fs::read_dir(at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, files);
            } else {
                files.insert(
                    path.strip_prefix(root).unwrap().to_owned(),
                    std::fs::read(path).unwrap(),
                );
            }
        }
    }
    let mut files = BTreeMap::new();
    walk(root, root, &mut files);
    files
}

fn write_cas(root: &std::path::Path, bytes: &[u8]) -> db::BlobId {
    let hash = db::BlobId::for_bytes(bytes);
    std::fs::write(
        root.join(".cell/publication/objects").join(hash.hex()),
        db::publication_object_codec::encode(bytes).unwrap(),
    )
    .unwrap();
    hash
}

fn read_cas(root: &std::path::Path, hash: db::BlobId) -> Vec<u8> {
    db::publication_object_codec::decode(
        std::fs::read(root.join(".cell/publication/objects").join(hash.hex())).unwrap(),
        hash,
        db::publication_object_codec::MAX_OBJECT_BYTES,
    )
    .unwrap()
}

fn encode_log(log: &cell_project::session_recovery::RecoveryLog) -> Vec<u8> {
    let mut rebuilt = cell_project::session_recovery::RecoveryLog::new(log.header.clone());
    for frame in &log.frames {
        rebuilt.push(frame.clone()).unwrap();
    }
    let bytes = rebuilt.encode().unwrap();
    let decoded = cell_project::session_recovery::RecoveryLog::decode(&bytes).unwrap();
    assert_eq!(decoded.log.header, log.header);
    assert_eq!(decoded.log.frames, log.frames);
    bytes
}
