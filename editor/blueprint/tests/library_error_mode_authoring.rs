//! Business capture changes one actual author node through the common Command.
use blueprint_editor::{author_commands::BlueprintAuthorPlan, function_library::*, *};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDocumentIdentityMap, ProjectDomainAdapter};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticValue};
use std::{collections::BTreeMap, sync::Arc};
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
fn name(x: &str) -> SemanticName {
    x.parse().unwrap()
}
fn entry(task: bool, errors: bool) -> LibraryCatalogEntry {
    let mut spec: LibrarySpec = serde_json::from_str(include_str!(
        "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    spec.id = "test.error_author".into();
    let callable = &mut spec.functions[0];
    callable.id = "work".into();
    callable.call_kind = if task {
        CallableKind::Task
    } else {
        CallableKind::Function
    };
    callable.inputs = vec![CallablePortSpec {
        key: "value".into(),
        name: "value".into(),
        value_type: ScalarType::Number,
        default: Some(AuthorValue::Number(0.5)),
        constraints: ScalarConstraints::None,
    }];
    callable.parameters = vec![];
    callable.outputs = vec![CallablePortSpec {
        key: "result".into(),
        name: "result".into(),
        value_type: ScalarType::Number,
        default: None,
        constraints: ScalarConstraints::None,
    }];
    callable.errors = if errors {
        vec![CallableErrorSpec {
            code: "test.error_author.range".into(),
            name: "Range".into(),
            description: "declared business error".into(),
            retryable: false,
        }]
    } else {
        vec![]
    };
    spec.validate(Default::default()).unwrap();
    let reference = ExactCallableRef {
        identity: CallableIdentity {
            library: spec.identity(),
            function_id: "work".into(),
            contract_version: spec.functions[0].version.clone(),
            contract_digest: cell_blueprint_function::contract_digest(&spec, "work").unwrap(),
        },
        implementation: ImplementationRef::Builtin {
            implementation_release: "m6a-author-test".into(),
            targets: vec![LibraryTarget::Native, LibraryTarget::Web],
        },
    };
    LibraryCatalogEntry {
        library: Arc::new(spec),
        reference,
        package_source: None,
    }
}
fn sync_entry() -> LibraryCatalogEntry {
    let mut entry = entry(false, true);
    entry.reference.implementation = ImplementationRef::Wasm {
        package_digest: format!("sha256:{}", "b".repeat(64)),
        module_digest: format!("sha256:{}", "c".repeat(64)),
        abi_version: 1,
        profile: SYNC_NUMBER_ERRORS_WASM_PROFILE.into(),
        entry_key: 0,
    };
    entry
}
fn request(
    asset: db::AssetId,
    bytes: &[u8],
    revision: u64,
    kind: BlueprintEditKind,
) -> SemanticActionRequest {
    let d = decode_program(bytes).unwrap();
    let def = d.attachment.inline_definition().unwrap();
    let graph = GraphTarget::Definition {
        definition: def.id,
        graph: d.main_graph,
    };
    let p = BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        graph,
        &BlueprintEditor::from_graph_data(def.graph(d.main_graph).unwrap()).unwrap(),
        kind,
    )
    .unwrap()
    .unwrap();
    SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: p.target,
        operation: name(p.operation),
        arguments: p.arguments,
        expected_revision: Some(revision),
        dry_run: false,
    }
}
fn call(doc: &BlueprintProgramDocument) -> &NodeData {
    doc.attachment.inline_definition().unwrap().graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::LibraryCall)
        .unwrap()
}
fn print(doc: &BlueprintProgramDocument) -> &NodeData {
    doc.attachment.inline_definition().unwrap().graphs[0]
        .data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::PrintString)
        .unwrap()
}
fn fresh(task: bool, errors: bool) -> (db::AssetId, Vec<u8>) {
    fresh_entry(entry(task, errors))
}
fn fresh_entry(entry: LibraryCatalogEntry) -> (db::AssetId, Vec<u8>) {
    let asset = SequenceIdGenerator::new(601_000_000).generate();
    let a = BlueprintProjectAdapter::new();
    let bytes = a.create_document(asset).unwrap();
    let r = request(
        asset,
        &bytes,
        0,
        BlueprintEditKind::CreateLibraryCall {
            entry,
            position: math::Vec2::new(300., 40.),
        },
    );
    let bytes = a.apply_action(asset, &bytes, 0, &r).unwrap().bytes;
    let r = request(
        asset,
        &bytes,
        1,
        BlueprintEditKind::Create {
            template: NodeTemplate::PrintString,
            position: math::Vec2::new(700., 40.),
        },
    );
    let bytes = a.apply_action(asset, &bytes, 1, &r).unwrap().bytes;
    (asset, bytes)
}
fn mode_request(
    asset: db::AssetId,
    bytes: &[u8],
    revision: u64,
    mode: LibraryErrorMode,
) -> SemanticActionRequest {
    request(
        asset,
        bytes,
        revision,
        BlueprintEditKind::SetLibraryErrorMode {
            node: call(&decode_program(bytes).unwrap()).id,
            mode,
        },
    )
}
fn mode(bytes: &[u8]) -> LibraryErrorMode {
    let doc = decode_program(bytes).unwrap();
    let NodeProperty::LibraryCall(c) = &call(&doc).property else {
        panic!()
    };
    c.error_mode
}
fn pin(node: &NodeData, key: &str) -> BlueprintPinId {
    let i = node
        .dynamic_pins
        .iter()
        .position(|p| p.id.as_ref() == key)
        .unwrap();
    node.pins[i]
}
fn print_pin(node: &NodeData, flow: bool) -> BlueprintPinId {
    (0..node.pin_count())
        .find_map(|i| {
            let p = node.pin(i).unwrap();
            (p.direction == PinDirection::Input
                && p.data_type == if flow { PinType::Flow } else { PinType::String })
            .then_some(node.pins[i])
        })
        .unwrap()
}
fn same_original_pins(before: &NodeData, after: &NodeData) {
    for (p, id) in before.dynamic_pins.iter().zip(&before.pins) {
        let index = after
            .dynamic_pins
            .iter()
            .position(|q| (p.direction, &p.id, p.port) == (q.direction, &q.id, q.port))
            .unwrap();
        assert_eq!(*id, after.pins[index]);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn mode_plan_query_noop_and_invalid_targets_keep_the_original_authority() {
    let frozen: serde_json::Value =
        serde_json::from_str(include_str!("fixtures/library-error-mode-typed.json")).unwrap();
    let frozen_library: LibrarySpec = serde_json::from_value(frozen["library"].clone()).unwrap();
    let frozen_reference: ExactCallableRef =
        serde_json::from_value(frozen["reference"].clone()).unwrap();
    assert_eq!(
        cell_blueprint_function::contract_digest(
            &frozen_library,
            &frozen_reference.identity.function_id
        )
        .unwrap(),
        frozen_reference.identity.contract_digest,
        "all embedded-host fixtures retain the actual frozen callable contract"
    );
    let (asset, bytes) = fresh(true, true);
    let a = BlueprintProjectAdapter::new();
    let doc = decode_program(&bytes).unwrap();
    let node = call(&doc);
    let r = mode_request(asset, &bytes, 2, LibraryErrorMode::CaptureBusiness);
    assert_eq!(r.operation.as_str(), "blueprint.library_error_mode");
    assert_eq!(
        r.arguments,
        BTreeMap::from([(
            name("blueprint.error_mode"),
            SemanticValue::Text("capture_business".into())
        )])
    );
    assert_eq!(
        r.target,
        node_semantic_ref(
            asset.into_raw(),
            GraphTarget::Definition {
                definition: doc.attachment.inline_definition().unwrap().id,
                graph: doc.main_graph
            },
            node.id
        )
    );
    let project = SequenceIdGenerator::new(601_100_000).generate();
    let q = a
        .query_snapshot_with_project(project, asset, &bytes, 2)
        .unwrap();
    let projected = q.nodes.iter().find(|n| n.reference == r.target).unwrap();
    assert_eq!(
        projected.properties[&name("blueprint.library_error_mode")].value,
        SemanticValue::Text("propagate".into())
    );
    assert!(
        projected
            .affordances
            .iter()
            .any(|op| op.operation == r.operation)
    );
    let noop = a
        .apply_action(
            asset,
            &bytes,
            2,
            &mode_request(asset, &bytes, 2, LibraryErrorMode::Propagate),
        )
        .unwrap();
    assert_eq!(noop.bytes, bytes);
    assert!(noop.diff.changes.is_empty());
    let working = a.open_working_state(asset, &bytes).unwrap().unwrap();
    let same_request = mode_request(asset, &bytes, 2, LibraryErrorMode::Propagate);
    let same = working
        .prepare_action(asset, 2, &same_request)
        .unwrap()
        .unwrap();
    assert!(
        working
            .is_noop_action(asset, 2, &same_request, &same)
            .unwrap()
    );
    let mut other_request = same_request.clone();
    other_request.request_id = SequenceIdGenerator::new(601_900_001).generate();
    assert!(
        !working
            .is_noop_action(asset, 2, &other_request, &same)
            .unwrap(),
        "the ephemeral proof is bound to the exact request identity"
    );
    let mut hidden_change = working.prepare_action(asset, 2, &r).unwrap().unwrap();
    hidden_change.diff.changes.clear();
    hidden_change.reverse_diff.changes.clear();
    assert!(
        !working
            .is_noop_action(asset, 2, &r, &hidden_change)
            .unwrap(),
        "empty Diff cannot classify a real signature change as no-op"
    );
    assert!(
        !working
            .is_noop_action(asset, 2, &same_request, &hidden_change)
            .unwrap(),
        "a prepared delta must match the exact authorized request"
    );
    let mut bad = r.clone();
    bad.expected_revision = Some(1);
    assert!(a.apply_action(asset, &bytes, 2, &bad).is_err());
    let mut bad = r.clone();
    bad.target = node_semantic_ref(
        asset.into_raw(),
        GraphTarget::Definition {
            definition: doc.attachment.inline_definition().unwrap().id,
            graph: SequenceIdGenerator::new(601_200_000).generate(),
        },
        node.id,
    );
    assert!(a.apply_action(asset, &bytes, 2, &bad).is_err());
    let mut bad = r;
    bad.arguments.insert(
        name("blueprint.error_mode"),
        SemanticValue::Text("capture_all".into()),
    );
    assert!(a.apply_action(asset, &bytes, 2, &bad).is_err());
    for (task, errors) in [(false, true), (true, false)] {
        let (asset, bytes) = fresh(task, errors);
        let r = mode_request(asset, &bytes, 2, LibraryErrorMode::CaptureBusiness);
        assert!(a.apply_action(asset, &bytes, 2, &r).is_err());
        let same = mode_request(asset, &bytes, 2, LibraryErrorMode::Propagate);
        assert!(a.apply_action(asset, &bytes, 2, &same).is_err());
        assert!(
            a.open_working_state(asset, &bytes)
                .unwrap()
                .unwrap()
                .prepare_action(asset, 2, &same)
                .is_err(),
            "no-op proof cannot bypass actual callable eligibility"
        );
        let d = decode_program(&bytes).unwrap();
        assert_eq!(mode(&bytes), LibraryErrorMode::Propagate);
        assert!(!error_mode_eligible(
            d.attachment.inline_definition().unwrap(),
            call(&d)
        ));
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn capture_sparse_delta_retains_original_pins_and_exact_undo_redo_images() {
    let (asset, bytes) = fresh(true, true);
    let a = BlueprintProjectAdapter::new();
    let before = decode_program(&bytes).unwrap();
    let r = mode_request(asset, &bytes, 2, LibraryErrorMode::CaptureBusiness);
    let state = a.open_working_state(asset, &bytes).unwrap().unwrap();
    let delta = state
        .prepare_action(asset, 2, &r)
        .unwrap()
        .expect("signature-only edit has one sparse node delta");
    assert_eq!(
        state.encode(),
        bytes,
        "preparation/cancellation cannot mutate author state"
    );
    let captured = state.transition(&delta.delta, false).unwrap();
    let encoded = captured.encode();
    let next = decode_program(&encoded).unwrap();
    same_original_pins(call(&before), call(&next));
    assert_eq!(call(&next).pins.len(), call(&before).pins.len() + 4);
    for key in ["code", "message", "field"] {
        let id = library_error_port_id(key).unwrap();
        assert!(call(&next).dynamic_pins.iter().any(|p| p.port == Some(id)
            && p.id.as_ref() == id.to_string()
            && p.data_type == PinType::String
            && p.direction == PinDirection::Output));
    }
    assert!(
        call(&next)
            .dynamic_pins
            .iter()
            .any(|p| p.id.as_ref() == "failed" && p.port.is_none() && p.data_type == PinType::Flow)
    );
    assert!(
        captured.encoded_size_upper_bound() >= encoded.len(),
        "shape-changing delta must charge pretty JSON growth"
    );
    assert_eq!(
        captured.transition(&delta.delta, true).unwrap().encode(),
        bytes
    );
    assert_eq!(
        captured
            .transition(&delta.delta, true)
            .unwrap()
            .transition(&delta.delta, false)
            .unwrap()
            .encode(),
        encoded
    );
    let full = a.apply_action(asset, &bytes, 2, &r).unwrap();
    let full_doc = decode_program(&full.bytes).unwrap();
    assert_eq!(call(&full_doc).property, call(&next).property);
    assert_eq!(call(&full_doc).dynamic_pins, call(&next).dynamic_pins);
    same_original_pins(call(&before), call(&full_doc));
    let off = mode_request(asset, &encoded, 3, LibraryErrorMode::Propagate);
    let off_delta = captured.prepare_action(asset, 3, &off).unwrap().unwrap();
    let off_state = captured.transition(&off_delta.delta, false).unwrap();
    let full_off = a.apply_action(asset, &encoded, 3, &off).unwrap();
    assert_eq!(off_state.encode(), full_off.bytes);
    assert_eq!(
        call(&decode_program(&off_state.encode()).unwrap()).pins,
        call(&before).pins
    );
    let reopened = a.open_working_state(asset, &encoded).unwrap().unwrap();
    assert_eq!(reopened.encode(), encoded);
    assert_eq!(encode_program(&next).unwrap(), encoded);
    let mut forged = delta.delta.clone();
    let mode = forged.get_mut("edit").unwrap();
    mode["after"]["pins"][0] = serde_json::to_value(print(&before).pins[0]).unwrap();
    assert!(state.transition(&forged, false).is_err());
    assert_eq!(state.encode(), bytes);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn every_connected_capture_output_refuses_disable_without_losing_a_wire_or_value() {
    for key in ["failed", "code", "message", "field"] {
        let (asset, bytes) = fresh(true, true);
        let a = BlueprintProjectAdapter::new();
        let r = mode_request(asset, &bytes, 2, LibraryErrorMode::CaptureBusiness);
        let bytes = a.apply_action(asset, &bytes, 2, &r).unwrap().bytes;
        let doc = decode_program(&bytes).unwrap();
        let output = if key == "failed" {
            "failed".into()
        } else {
            library_error_port_id(key).unwrap().to_string()
        };
        let r = request(
            asset,
            &bytes,
            3,
            BlueprintEditKind::Connect {
                from_node: call(&doc).id,
                from_pin: pin(call(&doc), &output),
                to_node: print(&doc).id,
                to_pin: print_pin(print(&doc), key == "failed"),
            },
        );
        let bytes = a.apply_action(asset, &bytes, 3, &r).unwrap().bytes;
        let r = mode_request(asset, &bytes, 4, LibraryErrorMode::Propagate);
        let error = a.apply_action(asset, &bytes, 4, &r).err().unwrap();
        assert!(error.to_string().contains("NeedsRebind"));
        let working = a.open_working_state(asset, &bytes).unwrap().unwrap();
        assert!(
            working
                .prepare_action(asset, 4, &r)
                .err()
                .unwrap()
                .to_string()
                .contains("NeedsRebind")
        );
        assert_eq!(working.encode(), bytes);
        let mut doc = decode_program(&bytes).unwrap();
        let node = call(&doc).id;
        let before = doc.attachment.inline_definition().unwrap().clone();
        let BehaviorSource::Inline { definition } = &mut doc.attachment.source else {
            panic!()
        };
        assert!(
            set_error_mode(
                definition,
                doc.main_graph,
                node,
                LibraryErrorMode::Propagate
            )
            .is_err()
        );
        assert_eq!(definition.as_ref(), &before);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn captured_fragment_and_whole_document_copy_keep_reserved_port_contracts() {
    let (asset, bytes) = fresh(true, true);
    let a = BlueprintProjectAdapter::new();
    let bytes = a
        .apply_action(
            asset,
            &bytes,
            2,
            &mode_request(asset, &bytes, 2, LibraryErrorMode::CaptureBusiness),
        )
        .unwrap()
        .bytes;
    let d = decode_program(&bytes).unwrap();
    let original = call(&d).clone();
    let fragment = copy_blueprint_fragment_for_definition(
        d.attachment.inline_definition().unwrap(),
        d.main_graph,
        &[original.id],
    )
    .unwrap();
    let paste = request(
        asset,
        &bytes,
        3,
        BlueprintEditKind::Paste {
            payload: fragment,
            offset: math::Vec2::new(30., 40.),
        },
    );
    let pasted = a.apply_action(asset, &bytes, 3, &paste).unwrap();
    let pasted = decode_program(&pasted.bytes).unwrap();
    let copied = pasted.attachment.inline_definition().unwrap().graphs[0]
        .data
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::LibraryCall && node.id != original.id)
        .unwrap();
    assert_ne!(copied.id, original.id);
    assert!(copied.pins.iter().all(|p| !original.pins.contains(p)));
    assert_eq!(copied.dynamic_pins, original.dynamic_pins);
    let NodeProperty::LibraryCall(c) = &copied.property else {
        panic!()
    };
    assert_eq!(c.error_mode, LibraryErrorMode::CaptureBusiness);
    let destination = SequenceIdGenerator::new(601_300_000).generate();
    let duplicate = a
        .duplicate_document_with_identities(
            asset,
            destination,
            &bytes,
            &ProjectDocumentIdentityMap {
                destination_project: None,
                assets: BTreeMap::from([(asset, destination)]),
                revisions: BTreeMap::new(),
            },
        )
        .unwrap();
    let duplicate = decode_program(&duplicate).unwrap();
    let copy = call(&duplicate);
    assert_ne!(copy.id, original.id);
    assert_eq!(copy.dynamic_pins, original.dynamic_pins);
    let NodeProperty::LibraryCall(c) = &copy.property else {
        panic!()
    };
    assert_eq!(c.error_mode, LibraryErrorMode::CaptureBusiness);
}

mod actual_session {
    use super::*;
    use cell_permission::{Effect, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
    use cell_project::*;
    use cell_storage::MemoryStorage;
    use std::collections::BTreeSet;
    type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
    struct Fixture {
        session: Session,
        principal: PrincipalContext,
        ids: SequenceIdGenerator,
        asset: db::AssetId,
    }
    impl Fixture {
        async fn new() -> Self {
            Self::new_with_sync(false).await
        }
        async fn new_with_sync(sync: bool) -> Self {
            let (asset, bytes) = if sync {
                fresh_entry(sync_entry())
            } else {
                fresh(true, true)
            };
            let mut ids = SequenceIdGenerator::new(601_400_000);
            let project = ids.generate();
            let principal = PrincipalContext::new(ids.generate());
            let mut catalog = db::ResourceCatalog::new(project, "Actual capture session");
            let now = chrono::Utc::now();
            catalog.assets.insert(
                asset,
                db::AssetRecord {
                    id: asset,
                    kind: db::AssetKind::Blueprint,
                    path: db::AssetPath::new("Main.bp").unwrap(),
                    display_name: "Main".into(),
                    tags: BTreeSet::new(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
            let scope = "project"
                .parse::<ScopePath>()
                .unwrap()
                .child(project.to_string())
                .unwrap();
            for cap in [
                "asset.view",
                "project.checkpoint",
                "project.resource.create",
                "project.resource.duplicate",
                "project.resource.delete",
                "project.resource.restore",
                "project.domain.edit",
                "project.domain.commit",
                "project.resource.rename",
            ] {
                catalog
                    .policies
                    .insert(PolicyRule::new(
                        ids.generate(),
                        SubjectSelector::Principal(principal.principal()),
                        cap.parse().unwrap(),
                        scope.clone(),
                        Effect::Allow,
                    ))
                    .unwrap();
            }
            let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
            state.working_copies.insert(
                asset,
                ProjectWorkingCopy {
                    domain: "cell.blueprint".into(),
                    revision: 0,
                    dirty: true,
                    bytes: Arc::new(bytes).into(),
                },
            );
            let mut session = Session::create(
                MemoryStorage::default(),
                state,
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(601_500_000),
                Default::default(),
            )
            .await
            .unwrap();
            session
                .register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
                .unwrap();
            let mut result = Self {
                session,
                principal,
                ids,
                asset,
            };
            let initial = result.project_request(ProjectCommand::CommitWorkingCopy {
                asset,
                message: "Initial validated library author fixture".into(),
            });
            let r = result.session.execute(&initial).await;
            assert_eq!(
                r.status,
                ProjectCommandStatus::Applied,
                "{:?}",
                r.diagnostics
            );
            result
        }
        fn project_request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
            ProjectCommandRequest {
                command_id: self.ids.generate(),
                expected_revision: self.session.revision(),
                principal: self.principal.clone(),
                label: "library mode actual Command".into(),
                merge_key: None,
                dry_run: false,
                command,
            }
        }
        async fn read(&self) -> ProjectWorkingCopy {
            self.session
                .read_domain_document(&self.principal, self.asset)
                .await
                .unwrap()
        }
        async fn same_mode(&mut self, node: NodeId, mode: LibraryErrorMode) {
            let before = self.read().await;
            let action = request(
                self.asset,
                &before.bytes,
                before.revision,
                BlueprintEditKind::SetLibraryErrorMode { node, mode },
            );
            let command = self.project_request(ProjectCommand::ApplySemanticAction {
                asset: self.asset,
                request: action,
            });
            #[cfg(feature = "memory-first-authoring")]
            {
                let r = self
                    .session
                    .accept_in_session(&ProjectSessionEditRequest {
                        command,
                        expected: self.session.edit_cursor(),
                    })
                    .await;
                assert_eq!(
                    r.status,
                    ProjectSessionEditStatus::AcceptedInSession,
                    "{:?}",
                    r.diagnostics
                );
            }
            #[cfg(not(feature = "memory-first-authoring"))]
            {
                let r = self.session.execute(&command).await;
                assert_eq!(
                    r.status,
                    ProjectCommandStatus::Validated,
                    "same-mode is a successful validated no-op: {:?}",
                    r.diagnostics
                );
            }
        }
        async fn edit(&mut self, kind: BlueprintEditKind, accepted: bool) {
            let before = self.read().await;
            let action = request(self.asset, &before.bytes, before.revision, kind);
            let command = self.project_request(ProjectCommand::ApplySemanticAction {
                asset: self.asset,
                request: action,
            });
            #[cfg(feature = "memory-first-authoring")]
            {
                let r = self
                    .session
                    .accept_in_session(&ProjectSessionEditRequest {
                        command,
                        expected: self.session.edit_cursor(),
                    })
                    .await;
                if accepted {
                    assert_eq!(
                        r.status,
                        ProjectSessionEditStatus::AcceptedInSession,
                        "{:?}",
                        r.diagnostics
                    );
                } else {
                    assert_ne!(r.status, ProjectSessionEditStatus::AcceptedInSession);
                    assert!(
                        r.diagnostics
                            .iter()
                            .any(|d| d.message.contains("NeedsRebind")),
                        "{:?}",
                        r.diagnostics
                    );
                }
            }
            #[cfg(not(feature = "memory-first-authoring"))]
            {
                let r = self.session.execute(&command).await;
                if accepted {
                    assert_eq!(
                        r.status,
                        ProjectCommandStatus::Applied,
                        "{:?}",
                        r.diagnostics
                    );
                } else {
                    assert_ne!(r.status, ProjectCommandStatus::Applied);
                    assert!(
                        r.diagnostics
                            .iter()
                            .any(|d| d.message.contains("NeedsRebind")),
                        "{:?}",
                        r.diagnostics
                    );
                }
            }
        }
        async fn history(&mut self, command: ProjectCommand) {
            let command = self.project_request(command);
            #[cfg(feature = "memory-first-authoring")]
            {
                let r = self
                    .session
                    .accept_in_session(&ProjectSessionEditRequest {
                        command,
                        expected: self.session.edit_cursor(),
                    })
                    .await;
                assert_eq!(
                    r.status,
                    ProjectSessionEditStatus::AcceptedInSession,
                    "{:?}",
                    r.diagnostics
                );
            }
            #[cfg(not(feature = "memory-first-authoring"))]
            {
                let r = self.session.execute(&command).await;
                assert_eq!(
                    r.status,
                    ProjectCommandStatus::Applied,
                    "{:?}",
                    r.diagnostics
                );
            }
        }
    }
    pub(super) async fn same_mode_has_no_author_or_history_change() {
        for mode in [
            LibraryErrorMode::Propagate,
            LibraryErrorMode::CaptureBusiness,
        ] {
            for large in [false, true] {
                let mut f = Fixture::new().await;
                let node = call(&decode_program(&f.read().await.bytes).unwrap()).id;
                if mode == LibraryErrorMode::CaptureBusiness {
                    f.edit(BlueprintEditKind::SetLibraryErrorMode { node, mode }, true)
                        .await;
                }
                if large {
                    f.edit(
                        BlueprintEditKind::SetProperty {
                            node,
                            name: "blueprint.title".into(),
                            value: SemanticValue::Text("large author node ".repeat(5_000)),
                        },
                        true,
                    )
                    .await;
                }
                let initial = f.read().await;
                let same_request = mode_request(f.asset, &initial.bytes, initial.revision, mode);
                let working = BlueprintProjectAdapter::new()
                    .open_working_state(f.asset, &initial.bytes)
                    .unwrap()
                    .unwrap();
                let proof = working
                    .prepare_action(f.asset, initial.revision, &same_request)
                    .unwrap()
                    .unwrap();
                assert!(serde_json::to_vec(&proof.delta).unwrap().len() < 2_048);
                assert!(
                    working.transition(&proof.delta, false).is_err(),
                    "ephemeral no-op proof is never a replayable author delta"
                );
                if large {
                    let other = if mode == LibraryErrorMode::Propagate {
                        LibraryErrorMode::CaptureBusiness
                    } else {
                        LibraryErrorMode::Propagate
                    };
                    assert!(
                        working
                            .prepare_action(
                                f.asset,
                                initial.revision,
                                &mode_request(f.asset, &initial.bytes, initial.revision, other)
                            )
                            .unwrap()
                            .is_none(),
                        "a real large-node change retains complete byte fallback"
                    );
                }
                let history = f.session.history_state();
                let cursor = f.session.edit_cursor();
                let revision = f.session.revision();
                f.same_mode(node, mode).await;
                assert_eq!(f.read().await.bytes, initial.bytes);
                assert_eq!(f.session.history_state(), history);
                assert_eq!(f.session.edit_cursor(), cursor);
                assert_eq!(
                    f.session.revision(),
                    revision,
                    "same mode has no publication"
                );
            }
        }
    }
    pub(super) async fn sync_capture_save_cold_reopen() {
        let mut f = Fixture::new_with_sync(true).await;
        let initial = f.read().await;
        let node = call(&decode_program(&initial.bytes).unwrap()).id;
        f.edit(
            BlueprintEditKind::SetLibraryErrorMode {
                node,
                mode: LibraryErrorMode::CaptureBusiness,
            },
            true,
        )
        .await;
        let captured = f.read().await;
        let save = f.project_request(ProjectCommand::SaveAll);
        #[cfg(feature = "memory-first-authoring")]
        {
            let r = f
                .session
                .save_all_in_session(&save, f.session.edit_cursor())
                .await;
            assert_eq!(
                r.command.status,
                ProjectCommandStatus::Applied,
                "{:?}",
                r.command.diagnostics
            );
        }
        #[cfg(not(feature = "memory-first-authoring"))]
        {
            let r = f.session.execute(&save).await;
            assert_eq!(
                r.status,
                ProjectCommandStatus::Applied,
                "{:?}",
                r.diagnostics
            );
        }
        let mut cold = Session::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(601_610_000),
            Default::default(),
        )
        .await
        .unwrap();
        cold.register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
            .unwrap();
        let bytes = cold
            .read_domain_document(&f.principal, f.asset)
            .await
            .unwrap()
            .bytes;
        assert_eq!(bytes, captured.bytes);
        assert_eq!(mode(&bytes), LibraryErrorMode::CaptureBusiness);
        assert_eq!(
            call(&decode_program(&bytes).unwrap()).pins,
            call(&decode_program(&captured.bytes).unwrap()).pins
        );
    }
    pub(super) async fn continuous_capture_connect_disable_and_cold_reopen() {
        continuous_mode_session(false).await;
    }
    pub(super) async fn sync_continuous_mode_session() {
        continuous_mode_session(true).await;
    }
    async fn continuous_mode_session(sync: bool) {
        for output in ["failed", "code"] {
            let mut f = Fixture::new_with_sync(sync).await;
            let initial = f.read().await;
            let initial_node = call(&decode_program(&initial.bytes).unwrap()).clone();
            let history = f.session.history_state();
            #[cfg(feature = "memory-first-authoring")]
            let cursor = f.session.edit_cursor();
            f.edit(
                BlueprintEditKind::SetLibraryErrorMode {
                    node: initial_node.id,
                    mode: LibraryErrorMode::CaptureBusiness,
                },
                true,
            )
            .await;
            assert_eq!(
                f.session.history_state().undo_len,
                history.undo_len + 1,
                "one confirmation is one history item"
            );
            #[cfg(feature = "memory-first-authoring")]
            assert_eq!(f.session.edit_cursor().seq, cursor.seq + 1);
            let captured = f.read().await;
            let d = decode_program(&captured.bytes).unwrap();
            let key = if output == "failed" {
                "failed".into()
            } else {
                library_error_port_id(output).unwrap().to_string()
            };
            let from = pin(call(&d), &key);
            let to = print_pin(print(&d), output == "failed");
            f.edit(
                BlueprintEditKind::Connect {
                    from_node: call(&d).id,
                    from_pin: from,
                    to_node: print(&d).id,
                    to_pin: to,
                },
                true,
            )
            .await;
            let connected = f.read().await;
            let before_history = f.session.history_state();
            let before_cursor = f.session.edit_cursor();
            let before_revision = f.session.revision();
            // This exact sequence exercises a warm mode overlay followed by the
            // topology-changing full fallback. The next mode edit must see that wire.
            f.edit(
                BlueprintEditKind::SetLibraryErrorMode {
                    node: initial_node.id,
                    mode: LibraryErrorMode::Propagate,
                },
                false,
            )
            .await;
            assert_eq!(f.read().await.bytes, connected.bytes);
            assert_eq!(f.session.history_state(), before_history);
            assert_eq!(f.session.edit_cursor(), before_cursor);
            assert_eq!(f.session.revision(), before_revision);
            f.history(ProjectCommand::Undo).await;
            assert_eq!(f.read().await.bytes, captured.bytes);
            f.history(ProjectCommand::Undo).await;
            assert_eq!(f.read().await.bytes, initial.bytes);
            f.history(ProjectCommand::Redo).await;
            assert_eq!(f.read().await.bytes, captured.bytes);
            f.history(ProjectCommand::Redo).await;
            assert_eq!(f.read().await.bytes, connected.bytes);
            f.edit(
                BlueprintEditKind::Disconnect {
                    node: initial_node.id,
                    pin: from,
                },
                true,
            )
            .await;
            f.edit(
                BlueprintEditKind::SetLibraryErrorMode {
                    node: initial_node.id,
                    mode: LibraryErrorMode::Propagate,
                },
                true,
            )
            .await;
            let final_copy = f.read().await;
            let final_doc = decode_program(&final_copy.bytes).unwrap();
            assert_eq!(call(&final_doc).pins, initial_node.pins);
            assert_eq!(mode(&final_copy.bytes), LibraryErrorMode::Propagate);
            let property = serde_json::to_value(&call(&final_doc).property).unwrap();
            assert!(
                property["value"].get("error_mode").is_none(),
                "default mode keeps the old omitted wire shape"
            );
            let save = f.project_request(ProjectCommand::SaveAll);
            #[cfg(feature = "memory-first-authoring")]
            {
                let r = f
                    .session
                    .save_all_in_session(&save, f.session.edit_cursor())
                    .await;
                assert_eq!(
                    r.command.status,
                    ProjectCommandStatus::Applied,
                    "{:?}",
                    r.command.diagnostics
                );
            }
            #[cfg(not(feature = "memory-first-authoring"))]
            {
                let r = f.session.execute(&save).await;
                assert_eq!(
                    r.status,
                    ProjectCommandStatus::Applied,
                    "{:?}",
                    r.diagnostics
                );
            }
            let mut cold = Session::open(
                f.session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(601_600_000),
                Default::default(),
            )
            .await
            .unwrap();
            cold.register_domain_adapter(Arc::new(BlueprintProjectAdapter::new()))
                .unwrap();
            assert_eq!(
                cold.read_domain_document(&f.principal, f.asset)
                    .await
                    .unwrap()
                    .bytes,
                final_copy.bytes
            );
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn actual_session_capture_connect_then_disable_never_reads_stale_base_topology() {
    pollster::block_on(actual_session::continuous_capture_connect_disable_and_cold_reopen());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn actual_session_capture_connect_then_disable_never_reads_stale_base_topology() {
    actual_session::continuous_capture_connect_disable_and_cold_reopen().await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn same_mode_command_has_no_author_or_history_change() {
    pollster::block_on(actual_session::same_mode_has_no_author_or_history_change());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn same_mode_command_has_no_author_or_history_change() {
    actual_session::same_mode_has_no_author_or_history_change().await;
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn m6d_sync_capture_command_retains_pins_and_sparse_undo_redo_reopen() {
    let (asset, bytes) = fresh_entry(sync_entry());
    let adapter = BlueprintProjectAdapter::new();
    let before = decode_program(&bytes).unwrap();
    let state = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let request = mode_request(asset, &bytes, 2, LibraryErrorMode::CaptureBusiness);
    let delta = state.prepare_action(asset, 2, &request).unwrap().unwrap();
    assert_eq!(
        state.encode(),
        bytes,
        "cancelled preparation changes no author state"
    );
    let captured = state.transition(&delta.delta, false).unwrap();
    let encoded = captured.encode();
    let next = decode_program(&encoded).unwrap();
    same_original_pins(call(&before), call(&next));
    assert_eq!(call(&next).pins.len(), call(&before).pins.len() + 6);
    for key in ["exec", "then", "failed"] {
        assert!(
            call(&next)
                .dynamic_pins
                .iter()
                .any(|pin| pin.id.as_ref() == key && pin.data_type == PinType::Flow)
        );
    }
    assert_eq!(
        captured.transition(&delta.delta, true).unwrap().encode(),
        bytes
    );
    assert_eq!(
        captured
            .transition(&delta.delta, true)
            .unwrap()
            .transition(&delta.delta, false)
            .unwrap()
            .encode(),
        encoded
    );
    let reopened = adapter
        .open_working_state(asset, &encoded)
        .unwrap()
        .unwrap();
    assert_eq!(reopened.encode(), encoded);
    let same = mode_request(asset, &encoded, 3, LibraryErrorMode::CaptureBusiness);
    let noop = reopened.prepare_action(asset, 3, &same).unwrap().unwrap();
    assert!(reopened.is_noop_action(asset, 3, &same, &noop).unwrap());
    let off = mode_request(asset, &encoded, 3, LibraryErrorMode::Propagate);
    let plain = adapter.apply_action(asset, &encoded, 3, &off).unwrap();
    assert_eq!(
        call(&decode_program(&plain.bytes).unwrap()).pins,
        call(&before).pins
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn m6d_sync_capture_disable_refuses_all_removed_flow_and_error_wires_atomically() {
    for key in ["then", "failed", "code", "message", "field"] {
        let (asset, bytes) = fresh_entry(sync_entry());
        let adapter = BlueprintProjectAdapter::new();
        let enable = mode_request(asset, &bytes, 2, LibraryErrorMode::CaptureBusiness);
        let bytes = adapter
            .apply_action(asset, &bytes, 2, &enable)
            .unwrap()
            .bytes;
        let doc = decode_program(&bytes).unwrap();
        let flow = matches!(key, "then" | "failed");
        let output = if flow {
            key.to_owned()
        } else {
            library_error_port_id(key).unwrap().to_string()
        };
        let connect = request(
            asset,
            &bytes,
            3,
            BlueprintEditKind::Connect {
                from_node: call(&doc).id,
                from_pin: pin(call(&doc), &output),
                to_node: print(&doc).id,
                to_pin: print_pin(print(&doc), flow),
            },
        );
        let bytes = adapter
            .apply_action(asset, &bytes, 3, &connect)
            .unwrap()
            .bytes;
        let off = mode_request(asset, &bytes, 4, LibraryErrorMode::Propagate);
        assert!(
            adapter
                .apply_action(asset, &bytes, 4, &off)
                .err()
                .unwrap()
                .to_string()
                .contains("NeedsRebind")
        );
        let state = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
        assert!(
            state
                .prepare_action(asset, 4, &off)
                .err()
                .unwrap()
                .to_string()
                .contains("NeedsRebind")
        );
        assert_eq!(state.encode(), bytes);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn m6d_sync_actual_project_command_undo_redo_and_cold_reopen() {
    pollster::block_on(actual_session::sync_continuous_mode_session());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn m6d_sync_actual_project_command_undo_redo_and_cold_reopen() {
    actual_session::sync_continuous_mode_session().await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn m6d_sync_captured_current_graph_survives_save_and_cold_project_open() {
    pollster::block_on(actual_session::sync_capture_save_cold_reopen());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn m6d_sync_captured_current_graph_survives_save_and_cold_project_open() {
    actual_session::sync_capture_save_cold_reopen().await;
}
