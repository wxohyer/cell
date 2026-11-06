//! Real, unregistered SDK archive through Native Reference import, author Commands,
//! exact Saved, and a new OS process. Run explicitly with CELL_GENERIC_SDK_ROOT.
//! Candidate graph construction uses domain author rules; it is not evidence that
//! Reference library_call_create is implemented. Actual VM/GUI execution is separate.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]

use blueprint_editor::{function_library::*, *};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};

const TASK: &str =
    "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1c-20261101/generic-redesign";
const PROFILE: &str = "qa.generic-sdk-reference.v1";
const LIMIT: usize = 32 << 20;

fn acceptance_root(fallback: impl AsRef<Path>) -> PathBuf {
    std::env::var_os("CELL_FORMAT_QA_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| fallback.as_ref().to_path_buf())
}

/// A separate, finite read-oracle job. Its reservations do not credit the
/// production Command, and are not allocator/performance evidence.
#[derive(Default)]
struct OracleBudget {
    work: u64,
    stage: u64,
    resident: u64,
}
impl ProjectDomainPreparationBudget for OracleBudget {
    fn reserve(&mut self, work: u64, stage: u64, resident: u64) -> Result<(), ProjectCommandError> {
        let next = (
            self.work.checked_add(work),
            self.stage.checked_add(stage),
            self.resident.checked_add(resident),
        );
        match next {
            (Some(w), Some(s), Some(r)) if w <= 256 << 20 && s <= 64 << 20 && r <= 64 << 20 => {
                (self.work, self.stage, self.resident) = (w, s, r);
                Ok(())
            }
            _ => Err(ProjectCommandError::new(
                ProjectErrorCode::BudgetExceeded,
                "SDK read-oracle job budget",
            )),
        }
    }
}
fn prepared_adapter() -> BlueprintProjectAdapter {
    let adapter = BlueprintProjectAdapter::new();
    adapter
        .prepare_environment(&mut OracleBudget::default())
        .unwrap();
    adapter
}

fn json(path: &Path, value: &impl serde::Serialize) {
    std::fs::write(path, serde_json::to_vec_pretty(value).unwrap()).unwrap();
}
fn provider(directory: &Path) -> ProjectStoreProviderHandle {
    let p: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(directory.join("user-state")),
    );
    p.register_domain_adapters(vec![
        Arc::new(BlueprintProjectAdapter::new()),
        Arc::new(FunctionPackageProjectAdapter),
    ])
    .unwrap();
    p.register_creation_template(Arc::new(
        BlueprintCreationTemplate::new(
            PROFILE,
            vec![ProjectTemplateAsset {
                kind: db::AssetKind::Blueprint,
                path: db::AssetPath::new("Source.bp").unwrap(),
                display_name: "SDK source owner".into(),
            }],
        )
        .unwrap(),
    ))
    .unwrap();
    p
}
async fn author(s: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
    s.read_author_document(
        ProjectAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: LIMIT as u64,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}
fn raw(a: &ProjectAuthorDocument) -> Vec<u8> {
    a.document.bytes.materialize(LIMIT).unwrap().to_vec()
}
async fn saved(s: &ProjectSessionHandle, asset: db::AssetId) -> ProjectSavedAuthorDocument {
    s.read_saved_author_document(
        ProjectSavedAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset,
            revision: s.current_catalog().unwrap().assets[&asset]
                .current_revision
                .unwrap(),
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: LIMIT as u64,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}
/// Exact immutable import material is independent of the logical Saved choice.
/// Read through the original session API after Preserve; never substitute the
/// asset's latest revision when checking an allocated or retained package pin.
async fn verify_immutable_package(
    s: &ProjectSessionHandle,
    source: ImportAssetIdentity,
    descriptor: &FunctionPackageDocument,
    expected_body: &[u8],
    archive: &[u8],
    proof: &Path,
) {
    let revision = source.revision.expect("exact immutable package revision");
    let catalog = s.current_catalog().unwrap();
    let record = &catalog.revisions[&revision];
    assert_eq!(record.id, revision);
    assert_eq!(record.asset_id, source.asset);
    assert_eq!(catalog.assets[&source.asset].kind, function_package_kind());
    let project_revision = s.current_project_revision().unwrap();
    let exact = s
        .read_saved_author_document(
            ProjectSavedAuthorDocumentRequest {
                project: s.manifest().project_id,
                asset: source.asset,
                revision,
                expected_project_revision: project_revision,
                max_bytes: LIMIT as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    assert_eq!(exact.project, s.manifest().project_id);
    assert_eq!(exact.asset, source.asset);
    assert_eq!(exact.revision, revision);
    assert_eq!(exact.kind, function_package_kind());
    assert_eq!(exact.bytes, expected_body);
    assert_eq!(exact.hash, db::BlobId::for_bytes(expected_body));
    assert_eq!(
        decode_function_package_document(&exact.bytes).unwrap(),
        *descriptor
    );
    let mut roles = BTreeMap::from([(
        "content".to_owned(),
        (exact.hash, expected_body.len() as u64),
    )]);
    for chunk in &descriptor.chunks {
        assert!(
            roles
                .insert(chunk.role.clone(), (chunk.blob, chunk.len))
                .is_none()
        );
        let blob = s
            .read_resource_blob(
                ProjectResourceBlobRequest {
                    project: s.manifest().project_id,
                    asset: source.asset,
                    revision,
                    role: chunk.role.clone(),
                    max_bytes: chunk.len,
                    expected_project_revision: Some(project_revision),
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(blob.project, s.manifest().project_id);
        assert_eq!(blob.asset, source.asset);
        assert_eq!(blob.revision, revision);
        assert_eq!(blob.role, chunk.role);
        assert_eq!(blob.blob, chunk.blob);
        assert_eq!(
            blob.bytes,
            archive[chunk.offset as usize..(chunk.offset + chunk.len) as usize]
        );
    }
    assert_eq!(record.blobs.len(), roles.len());
    assert_eq!(
        record
            .blobs
            .iter()
            .map(|b| (b.role.clone(), (b.blob, b.len)))
            .collect::<BTreeMap<_, _>>(),
        roles
    );
    json(
        proof,
        &serde_json::json!({"immutable_source":source,"body_hash":exact.hash,"roles":record.blobs,
        "current_saved_revision":catalog.assets[&source.asset].current_revision,
        "logical_saved_selection_is_not_inferred_from_this_exact_lookup":true}),
    );
}
async fn edit(s: &ProjectSessionHandle, command: ProjectCommand) -> ProjectSessionEditResult {
    let r = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            command,
            "真实 SDK Reference 验收".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        r.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        r.diagnostics
    );
    r
}
async fn preserve(s: &ProjectSessionHandle, asset: db::AssetId) -> Vec<u8> {
    let bytes = raw(&author(s, asset).await);
    let plan = s
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Preserve,
            "SDK Preserve".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    let r = s.apply_prepared_session_save(plan).await.unwrap();
    assert_eq!(
        r.command.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        r.command.diagnostics
    );
    assert_eq!(raw(&author(s, asset).await), bytes);
    assert_eq!(
        saved(s, asset).await.bytes,
        bytes,
        "Saved must select exactly this author image"
    );
    assert_eq!(
        s.flush_session_recovery().await.unwrap(),
        s.edit_cursor().unwrap().seq
    );
    assert!(
        s.session_is_fully_published(s.manifest().project_id, s.edit_cursor().unwrap())
            .unwrap(),
        "Preserve Applied and recovery flush must publish this exact author cursor"
    );
    bytes
}
fn library_node(doc: &BlueprintProgramDocument) -> &NodeData {
    doc.attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::LibraryCall)
        .unwrap()
}
fn target(doc: &BlueprintProgramDocument) -> GraphTarget {
    GraphTarget::Definition {
        definition: doc.attachment.inline_definition().unwrap().id,
        graph: doc.main_graph,
    }
}
fn property(
    asset: db::AssetId,
    a: &ProjectAuthorDocument,
    name: &str,
    value: SemanticValue,
) -> SemanticActionRequest {
    let doc = decode_program(&raw(a)).unwrap();
    SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: node_semantic_ref(asset.into_raw(), target(&doc), library_node(&doc).id),
        operation: "blueprint.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.property_name".parse().unwrap(),
                SemanticValue::Text(name.into()),
            ),
            ("blueprint.property_value".parse().unwrap(), value),
        ]),
        expected_revision: Some(a.document.revision),
        dry_run: false,
    }
}
fn gain_value(doc: &BlueprintProgramDocument, gain: f64) -> SemanticValue {
    let import = &doc.attachment.inline_definition().unwrap().library_imports[0];
    let spec = &import.library.functions[0];
    let parameter = spec.parameters.iter().find(|p| p.key == "gain").unwrap();
    override_value(
        derive_parameter_id(import.library.namespace, &spec.id, &parameter.key).unwrap(),
        SemanticValue::Number(gain),
    )
}
/// AuthorFieldFacet: complete domain rows and exact author-leaf witnesses.
/// Whole graph/attachment records are duplicate materializations, independently
/// checked byte-for-byte below; the normal NodeDelta receipt carries leaves.
/// No public query, pagination, value truncation or label shortening is used.
fn author_field_snapshot(asset: db::AssetId, source: &ProjectAuthorDocument) -> SemanticSnapshot {
    let bytes = raw(source);
    let document = decode_program(&bytes).unwrap();
    let adapter = BlueprintProjectAdapter::new();
    let mut budget = OracleBudget::default();
    adapter.prepare_environment(&mut budget).unwrap();
    let upper = adapter
        .working_state_open_upper_bound(asset, &bytes, &mut budget)
        .unwrap()
        .unwrap();
    budget
        .reserve(upper.work_units, upper.staged_bytes, upper.resident_bytes)
        .unwrap();
    // Explicit full-projection allowance, paid before materialization. This
    // oracle accepts at most LIMIT bytes of complete serialized projection.
    budget
        .reserve((LIMIT * 4) as u64, LIMIT as u64, LIMIT as u64)
        .unwrap();
    let mut snapshot = adapter
        .author_snapshot(asset, &bytes, source.document.revision)
        .unwrap();
    assert!(snapshot.scope.is_none() && snapshot.next_cursor.is_none());
    assert!(serde_json::to_vec(&snapshot).unwrap().len() <= LIMIT);
    let definition = document.attachment.inline_definition().unwrap();
    for graph in &definition.graphs {
        let address = graph_semantic_ref(
            asset.into_raw(),
            GraphTarget::Definition {
                definition: definition.id,
                graph: graph.id,
            },
        );
        let row = snapshot
            .nodes
            .iter_mut()
            .find(|n| n.reference == address)
            .unwrap();
        let record = row
            .properties
            .remove("behavior.graph_record")
            .expect("unpruned exact graph record");
        assert_eq!(
            record.value,
            SemanticValue::Text(serde_json::to_string(&graph.data).unwrap()),
            "full graph record includes all nodes, Pin IDs, order, edges and routes"
        );
    }
    let address =
        attachment_authoring::attachment_ref(asset.into_raw(), document.attachment.slot_id);
    let row = snapshot
        .nodes
        .iter_mut()
        .find(|n| n.reference == address)
        .unwrap();
    let record = row
        .properties
        .remove("behavior.attachment_record")
        .expect("unpruned exact attachment record");
    assert_eq!(
        record.value,
        SemanticValue::Text(serde_json::to_string(&document.attachment).unwrap()),
        "full attachment record retains the complete library/spec/exact-source closure"
    );
    assert!(
        snapshot
            .nodes
            .iter()
            .all(|row| row.properties.keys().all(|key| !matches!(
                key.as_str(),
                "behavior.graph_record_bytes"
                    | "behavior.initial_value_record_bytes"
                    | "behavior.omitted_fields"
            )))
    );
    snapshot
}
fn author_field_diff(
    asset: db::AssetId,
    before: &ProjectAuthorDocument,
    after: &ProjectAuthorDocument,
) -> SemanticDiff {
    let b = author_field_snapshot(asset, before);
    let a = author_field_snapshot(asset, after);
    let mut diff = diff_complete_snapshots(&b, &a).unwrap();
    let bd = decode_program(&raw(before)).unwrap();
    let ad = decode_program(&raw(after)).unwrap();
    let before_definition = bd.attachment.inline_definition().unwrap();
    let after_definition = ad.attachment.inline_definition().unwrap();
    let text =
        |value: serde_json::Value| SemanticValue::Text(serde_json::to_string(&value).unwrap());
    // Independently rebuild every changed typed author leaf from full documents.
    // No witness is read from, selected by, or discarded from the actual receipt.
    for graph in &before_definition.graphs {
        let next = after_definition.graph(graph.id).unwrap();
        for node in &graph.data.nodes {
            let new = next.nodes.iter().find(|n| n.id == node.id).unwrap();
            let address = node_semantic_ref(
                asset.into_raw(),
                GraphTarget::Definition {
                    definition: before_definition.id,
                    graph: graph.id,
                },
                node.id,
            );
            for (field, old, new) in [
                (
                    "behavior.node_title",
                    serde_json::to_value(&node.title).unwrap(),
                    serde_json::to_value(&new.title).unwrap(),
                ),
                (
                    "behavior.node_enabled",
                    serde_json::to_value(node.enabled).unwrap(),
                    serde_json::to_value(new.enabled).unwrap(),
                ),
                (
                    "behavior.node_property",
                    serde_json::to_value(&node.property).unwrap(),
                    serde_json::to_value(&new.property).unwrap(),
                ),
                (
                    "behavior.node_presentation",
                    serde_json::to_value(graph.data.presentation.nodes.get(&node.id)).unwrap(),
                    serde_json::to_value(next.presentation.nodes.get(&node.id)).unwrap(),
                ),
            ] {
                if old != new {
                    diff.changes.push(SemanticChange::PropertyChanged {
                        target: address.clone(),
                        property: field.parse().unwrap(),
                        before: Some(text(old)),
                        after: Some(text(new)),
                    });
                }
            }
        }
    }
    diff
}
fn assert_complete_diff(actual: &SemanticDiff, expected: &SemanticDiff) {
    assert_eq!(
        actual.changes.len(),
        expected.changes.len(),
        "the author-field facet must cover the entire receipt"
    );
    for change in &expected.changes {
        assert_eq!(
            actual.changes.iter().filter(|c| *c == change).count(),
            expected.changes.iter().filter(|c| *c == change).count(),
            "complete change and duplicate multiplicity differ: {change:?}"
        );
    }
}
fn receipt_diff(r: &ProjectSessionEditResult, asset: db::AssetId) -> &SemanticDiff {
    let diffs: Vec<_> = r
        .changes
        .iter()
        .filter_map(|c| match c {
            ProjectChange::Semantic { asset: a, diff, .. } if *a == asset => Some(diff),
            _ => None,
        })
        .collect();
    assert_eq!(diffs.len(), 1, "one complete owning semantic change");
    diffs[0]
}
fn invariants(before: &[u8], after: &[u8]) {
    let b = decode_program(before).unwrap();
    let a = decode_program(after).unwrap();
    assert_eq!(b.main_graph, a.main_graph);
    let bd = b.attachment.inline_definition().unwrap();
    let ad = a.attachment.inline_definition().unwrap();
    assert_eq!(bd.id, ad.id);
    assert_eq!(
        bd.library_imports, ad.library_imports,
        "exact library/package provenance must stay intact"
    );
    assert_eq!(
        bd.graph(b.main_graph).unwrap().connections,
        ad.graph(a.main_graph).unwrap().connections
    );
    assert_eq!(
        bd.graph(b.main_graph).unwrap().presentation.routes,
        ad.graph(a.main_graph).unwrap().presentation.routes
    );
    assert_eq!(library_node(&b).id, library_node(&a).id);
    assert_eq!(library_node(&b).pins, library_node(&a).pins);
    assert_eq!(library_node(&b).dynamic_pins, library_node(&a).dynamic_pins);
}
/// Independent expected author image for this test's declared operations. Start
/// with the entire canonical document and change only the requested leaf; every
/// other author byte/ID/order/edge/route/declaration must remain exact.
fn expected_author(asset: db::AssetId, before: &[u8], request: &SemanticActionRequest) -> Vec<u8> {
    let mut doc = decode_program(before).unwrap();
    let graph = doc.main_graph;
    let address = target(&doc);
    let node = library_node(&doc).id;
    match request.operation.as_str() {
        "blueprint.property_set" => {
            assert_eq!(
                request.target,
                node_semantic_ref(asset.into_raw(), address, node)
            );
            let SemanticValue::Text(name) = &request.arguments[&"blueprint.property_name"
                .parse::<cell_semantics::SemanticName>()
                .unwrap()]
            else {
                panic!("property name")
            };
            let value = &request.arguments[&"blueprint.property_value"
                .parse::<cell_semantics::SemanticName>()
                .unwrap()];
            let data = &mut doc
                .attachment
                .inline_definition_mut()
                .unwrap()
                .graphs
                .iter_mut()
                .find(|g| g.id == graph)
                .unwrap()
                .data;
            let author = data.nodes.iter_mut().find(|n| n.id == node).unwrap();
            match (name.as_str(), value) {
                ("blueprint.title", SemanticValue::Text(value)) => author.title = value.clone(),
                ("blueprint.enabled", SemanticValue::Bool(value)) => author.enabled = *value,
                (
                    "blueprint.library_input" | "blueprint.library_parameter",
                    SemanticValue::Object(values),
                ) => {
                    assert_eq!(values.len(), 2);
                    let SemanticValue::Text(field) = &values[&"library.field"
                        .parse::<cell_semantics::SemanticName>()
                        .unwrap()]
                    else {
                        panic!("field ID")
                    };
                    let SemanticValue::Number(value) = &values[&"library.value"
                        .parse::<cell_semantics::SemanticName>()
                        .unwrap()]
                    else {
                        panic!("this fixture declares Number overrides")
                    };
                    assert!(value.is_finite() && *value != 0.);
                    let NodeProperty::LibraryCall(call) = &mut author.property else {
                        panic!("real LibraryCall")
                    };
                    if name == "blueprint.library_input" {
                        call.input_overrides
                            .insert(field.parse().unwrap(), AuthorValue::Number(*value));
                    } else {
                        call.parameter_overrides
                            .insert(field.parse().unwrap(), AuthorValue::Number(*value));
                    }
                }
                _ => panic!("oracle must explicitly support each added author operation"),
            }
        }
        "blueprint.nodes_move" => {
            assert_eq!(
                request.target,
                graph_semantic_ref(asset.into_raw(), address)
            );
            let SemanticValue::List(nodes) = &request.arguments[&"blueprint.nodes"
                .parse::<cell_semantics::SemanticName>()
                .unwrap()]
            else {
                panic!("nodes")
            };
            assert_eq!(
                nodes,
                &vec![SemanticValue::Reference(Box::new(node_semantic_ref(
                    asset.into_raw(),
                    address,
                    node
                )))]
            );
            let SemanticValue::List(positions) = &request.arguments[&"blueprint.positions"
                .parse::<cell_semantics::SemanticName>()
                .unwrap()]
            else {
                panic!("positions")
            };
            assert_eq!(positions.len(), 1);
            let SemanticValue::List(position) = &positions[0] else {
                panic!("position")
            };
            assert_eq!(position.len(), 2);
            let coordinate = |value: &SemanticValue| {
                let SemanticValue::Number(n) = value else {
                    panic!("coordinate")
                };
                let value = *n as f32;
                assert_eq!(f64::from(value), *n, "fixture uses exact f32 positions");
                value
            };
            let data = &mut doc
                .attachment
                .inline_definition_mut()
                .unwrap()
                .graphs
                .iter_mut()
                .find(|g| g.id == graph)
                .unwrap()
                .data;
            data.presentation.nodes.get_mut(&node).unwrap().position =
                [coordinate(&position[0]), coordinate(&position[1])];
        }
        _ => panic!("unsupported SDK acceptance oracle operation"),
    }
    encode_program(&doc).unwrap()
}
async fn checked(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    request: SemanticActionRequest,
    dir: &Path,
    label: &str,
) {
    let b = author(s, asset).await;
    let expected = expected_author(asset, &raw(&b), &request);
    let history = s.history_state().unwrap();
    let r = edit(s, ProjectCommand::ApplySemanticAction { asset, request }).await;
    assert_eq!(r.to.seq, r.from.seq + 1);
    assert_eq!(r.history.undo_len, history.undo_len + 1);
    let a = author(s, asset).await;
    assert_eq!(
        raw(&a),
        expected,
        "complete canonical author equals only the requested change"
    );
    let forward = author_field_diff(asset, &b, &a);
    assert_complete_diff(receipt_diff(&r, asset), &forward);
    invariants(&raw(&b), &raw(&a));
    let undo = edit(s, ProjectCommand::Undo).await;
    let restored = author(s, asset).await;
    assert_eq!(raw(&restored), raw(&b));
    let reverse = author_field_diff(asset, &a, &restored);
    assert_complete_diff(receipt_diff(&undo, asset), &reverse);
    let redo = edit(s, ProjectCommand::Redo).await;
    let again = author(s, asset).await;
    assert_eq!(raw(&again), raw(&a));
    assert_complete_diff(
        receipt_diff(&redo, asset),
        &author_field_diff(asset, &restored, &again),
    );
    json(
        &dir.join(format!("{label}.json")),
        &serde_json::json!({"forward":r,"undo":undo,"redo":redo,"before":raw(&b),"after":raw(&a),"expected_author":expected,"oracle_facet":"AuthorFieldFacet; exact graph/attachment materializations separately checked, no query pruning","expected_forward":forward,"expected_reverse":reverse}),
    );
}

/// Build a portable author candidate using the real domain LibraryCall producer.
/// It will be installed only by reviewed ImportResourceGraph, with the complete
/// original saved library/chunks included in the source closure.
fn candidate(bytes: &[u8], entry: LibraryCatalogEntry) -> Vec<u8> {
    let mut doc = decode_program(bytes).unwrap();
    let graph = doc.main_graph;
    let d = doc.attachment.inline_definition_mut().unwrap();
    let call = create_call(d, graph, entry, [280., 0.]).unwrap();
    for (key, value) in [("left", 2.), ("right", 10.), ("weight", 0.25)] {
        let import = &d.library_imports[0];
        let spec = &import.library.functions[0];
        let id = derive_port_id(
            import.library.namespace,
            &spec.id,
            CallablePortRole::Input,
            key,
        )
        .unwrap();
        let mut property = d
            .graph(graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.id == call)
            .unwrap()
            .property
            .clone();
        apply_override(
            d,
            &mut property,
            "blueprint.library_input",
            &override_value(id, SemanticValue::Number(value)),
        )
        .unwrap();
        d.graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data
            .nodes
            .iter_mut()
            .find(|n| n.id == call)
            .unwrap()
            .property = property;
    }
    let mut editor = BlueprintEditor::from_graph_data(d.graph(graph).unwrap()).unwrap();
    let ready = editor
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    let format = editor.add_node(NodeTemplate::FormatText, math::Vec2::new(560., 160.));
    editor.node_mut(format).unwrap().property = NodeProperty::Text("SDK affine={0}".into());
    let print = editor.add_node(NodeTemplate::PrintString, math::Vec2::new(840., 0.));
    let pin = |editor: &BlueprintEditor, node, ty, direction| {
        editor
            .node(node)
            .unwrap()
            .pins()
            .iter()
            .position(|p| p.data_type == ty && p.direction == direction)
            .unwrap()
    };
    let flow_in = pin(&editor, call, PinType::Flow, PinDirection::Input);
    let flow_out = pin(&editor, call, PinType::Flow, PinDirection::Output);
    let result = pin(&editor, call, PinType::Number, PinDirection::Output);
    editor.connect(ready, 0, call, flow_in).unwrap();
    editor.connect(call, flow_out, print, 0).unwrap();
    editor.connect(call, result, format, 1).unwrap();
    editor.connect(format, 2, print, 1).unwrap();
    d.graphs.iter_mut().find(|g| g.id == graph).unwrap().data = editor.to_graph_data().unwrap();
    encode_program(&doc).unwrap()
}

async fn seed(
    s: &ProjectSessionHandle,
    source_bp: db::AssetId,
    archive: &[u8],
    dir: &Path,
) -> db::AssetId {
    let descriptor = FunctionPackageDocument::from_archive(archive).unwrap();
    assert_eq!(archive.len(), 159_792);
    assert_eq!(
        db::BlobId::for_bytes(archive).hex(),
        "9475756ccfd1c1dc0fcb56a09dfabddd86f62747b89bc4002df31ae9bcf4c730"
    );
    let destination = ProjectEntryRef::Project {
        id: s.manifest().project_id,
    };
    let pkg = prepare_function_package_import_retained(
        s.as_ref(),
        archive,
        destination.clone(),
        db::AssetPath::new("Original.cellfunclib").unwrap(),
        "Unregistered affine SDK".into(),
        s.current_project_revision().unwrap(),
        OperationContext::default(),
    )
    .await
    .unwrap();
    let source = *pkg
        .prepared
        .preview()
        .imported_assets
        .values()
        .next()
        .unwrap();
    json(
        &dir.join("package-import-preview.json"),
        pkg.prepared.preview(),
    );
    let result = s.apply_prepared(pkg.prepared).await.unwrap();
    assert_eq!(
        result.status,
        ProjectCommandStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
    assert_eq!(
        decode_function_package_document(&raw(&author(s, source.asset).await)).unwrap(),
        descriptor,
        "import confirmation installs the package in current memory"
    );
    assert!(
        !s.session_is_fully_published(s.manifest().project_id, s.edit_cursor().unwrap())
            .unwrap(),
        "Accepted import is not a Saved publication"
    );
    preserve(s, source_bp).await;
    let pkg_saved = saved(s, source.asset).await;
    assert_eq!(
        decode_function_package_document(&pkg_saved.bytes).unwrap(),
        descriptor
    );
    verify_immutable_package(
        s,
        source,
        &descriptor,
        &pkg_saved.bytes,
        archive,
        &dir.join("original-import-allocation-exact.json"),
    )
    .await;
    // The preview allocated immutable material. This exact post-Save version is
    // the actual selected package source for subsequent authoring/import.
    let source = ImportAssetIdentity {
        asset: pkg_saved.asset,
        revision: Some(pkg_saved.revision),
    };
    let module = &descriptor.modules[0];
    let callable = module
        .entries
        .iter()
        .find(|f| f.function_id == "affine_mix")
        .unwrap();
    let entry = LibraryCatalogEntry {
        library: Arc::new(descriptor.library.clone()),
        package_source: Some(blueprint_definition::LibraryPackageSource {
            project: s.manifest().project_id.into_raw(),
            asset: source.asset.into_raw(),
            revision: source.revision.unwrap().into_raw(),
        }),
        reference: ExactCallableRef {
            identity: CallableIdentity {
                library: descriptor.library.identity(),
                function_id: callable.function_id.clone(),
                contract_version: callable.contract_version.clone(),
                contract_digest: callable.contract_digest.clone(),
            },
            implementation: ImplementationRef::Wasm {
                package_digest: descriptor.package_digest.clone(),
                module_digest: module.sha256.clone(),
                entry_key: callable.entry_key,
                abi_version: module.abi_version,
                profile: module.profile.clone(),
            },
        },
    };
    entry.validate().unwrap();
    let original = raw(&author(s, source_bp).await);
    // This is a new external author candidate, with no claimed Accepted or Saved
    // version. The real project Source.bp remains completely untouched.
    let candidate_source: db::AssetId = SystemIdGenerator.generate();
    assert_ne!(candidate_source, source_bp);
    let empty = prepared_adapter()
        .create_document(candidate_source)
        .unwrap();
    let bytes = candidate(&empty, entry);
    std::fs::write(dir.join("source-domain-candidate.bp"), &bytes).unwrap();
    json(
        &dir.join("source-candidate-origin.json"),
        &serde_json::json!({
            "source_project": s.manifest().project_id,
            "source_asset": candidate_source,
            "source_saved_revision": null,
            "candidate_hash": db::BlobId::for_bytes(&bytes),
            "candidate_kind": "external-domain-candidate",
            "candidate_accepted_in_source_session": false,
            "candidate_is_saved_image": false,
            "library_node_producer": "blueprint_editor::function_library::create_call",
            "project_installation": "reviewed portable ImportResourceGraph",
            "project_library_call_create_verified": false
        }),
    );
    let context = OperationContext::default();
    let run = s
        .begin_import(
            ImportBudget::default(),
            s.current_project_revision().unwrap(),
            context.clone(),
        )
        .await
        .unwrap();
    let mut blobs = vec![];
    for c in &descriptor.chunks {
        let blob = s
            .stage_import_blob(
                &run,
                &archive[c.offset as usize..(c.offset + c.len) as usize],
                context.clone(),
            )
            .await
            .unwrap();
        blobs.push(ImportCandidateBlob {
            role: c.role.clone(),
            blob,
        });
    }
    let pk = CandidateAssetKey::new("library").unwrap();
    let bp = CandidateAssetKey::new("caller").unwrap();
    let graph = ImportCandidateGraph {
        assets: vec![
            ImportCandidateAsset {
                key: pk.clone(),
                kind: function_package_kind(),
                path: db::AssetPath::new("SDK.cellfunclib").unwrap(),
                display_name: "SDK affine".into(),
                tags: Default::default(),
                document: pkg_saved.bytes.clone(),
                blobs: blobs.clone(),
                bindings: BTreeMap::new(),
            },
            ImportCandidateAsset {
                key: bp.clone(),
                kind: db::AssetKind::Blueprint,
                path: db::AssetPath::new("SDK Caller.bp").unwrap(),
                display_name: "SDK affine runnable caller".into(),
                tags: Default::default(),
                document: bytes,
                blobs: vec![],
                bindings: BTreeMap::from([(
                    format!("{}:true", source.asset),
                    ImportAssetTarget::CandidateRevision {
                        key: pk.clone(),
                        source_revision: source.revision.unwrap(),
                    },
                )]),
            },
        ],
        package_project: Some(s.manifest().project_id),
        package_sources: BTreeMap::from([
            (pk.clone(), source),
            (
                bp.clone(),
                ImportAssetIdentity {
                    asset: candidate_source,
                    revision: None,
                },
            ),
        ]),
        package_saved_images: BTreeMap::from([(
            pk,
            vec![ImportPackageSavedImage {
                revision: pkg_saved.revision,
                hash: pkg_saved.hash,
                document: pkg_saved.bytes,
                blobs,
            }],
        )]),
    };
    let seal = s.seal_import(&run, context.clone()).await.unwrap();
    let plan = s
        .prepare_import_graph(
            seal,
            graph,
            destination,
            "导入真实 SDK 作者图".into(),
            s.current_project_revision().unwrap(),
            context,
        )
        .await
        .unwrap();
    let imported = plan.preview().imported_assets[&bp].asset;
    json(&dir.join("caller-import-preview.json"), plan.preview());
    let result = s.apply_prepared(plan).await.unwrap();
    assert_eq!(
        result.status,
        ProjectCommandStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
    json(&dir.join("caller-import-result.json"), &result);
    assert_eq!(raw(&author(s, source_bp).await), original);
    // The imported callable pins the remapped immutable package allocation.
    // This exact pin exists independently of the new asset's Saved selection.
    let imported_doc = decode_program(&raw(&author(s, imported).await)).unwrap();
    let import = &imported_doc
        .attachment
        .inline_definition()
        .unwrap()
        .library_imports[0];
    let source = import.package_source.unwrap();
    assert_ne!(source.asset, pkg_saved.asset.into_raw());
    assert_eq!(source.project, s.manifest().project_id.into_raw());
    let source_asset = db::AssetId::from_raw(source.asset);
    let pinned = db::AssetRevisionId::from_raw(source.revision);
    assert_eq!(
        s.current_catalog().unwrap().revisions[&pinned].asset_id,
        source_asset
    );
    assert_eq!(
        decode_function_package_document(&raw(&author(s, source_asset).await)).unwrap(),
        descriptor
    );
    assert!(
        !s.session_is_fully_published(s.manifest().project_id, s.edit_cursor().unwrap())
            .unwrap(),
        "caller graph import is Accepted before its explicit Preserve"
    );
    edit(
        s,
        ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: Some(imported),
        },
    )
    .await;
    preserve(s, imported).await;
    assert_eq!(
        decode_function_package_document(&saved(s, source_asset).await.bytes).unwrap(),
        descriptor
    );
    verify_immutable_package(
        s,
        ImportAssetIdentity {
            asset: source_asset,
            revision: Some(pinned),
        },
        &descriptor,
        &encode_function_package_document(&descriptor).unwrap(),
        archive,
        &dir.join("caller-package-pin-exact.json"),
    )
    .await;
    imported
}

async fn parent(dir: &Path) {
    let p = provider(dir);
    let s = ProjectLifecycleCommands::trusted_local(p.as_ref())
        .execute(ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: "Real SDK Reference".into(),
                locator: Some(ProjectLocator::DesktopPath(dir.join("sdk.cell"))),
            },
            PROFILE.into(),
        ))
        .await
        .into_session()
        .unwrap();
    let source = *s.current_catalog().unwrap().assets.keys().next().unwrap();
    let archive = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/g2-sdk/affine.cellfn"),
    )
    .unwrap();
    let asset = seed(&s, source, &archive, dir).await;
    let before = raw(&author(&s, asset).await);
    let saved_before = saved(&s, asset).await;
    for (name, value, label) in [
        (
            "blueprint.title",
            SemanticValue::Text("External SDK 字 \"title\"".into()),
            "title",
        ),
        ("blueprint.enabled", SemanticValue::Bool(false), "disabled"),
        ("blueprint.enabled", SemanticValue::Bool(true), "enabled"),
    ] {
        let a = author(&s, asset).await;
        checked(&s, asset, property(asset, &a, name, value), dir, label).await;
    }
    let a = author(&s, asset).await;
    let doc = decode_program(&raw(&a)).unwrap();
    let (_, editor) = prepared_adapter().decode_graph(&raw(&a), None).unwrap();
    let plan = author_commands::BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        target(&doc),
        &editor,
        BlueprintEditKind::Move {
            node: library_node(&doc).id,
            position: math::Vec2::new(360., 90.),
        },
    )
    .unwrap()
    .unwrap();
    checked(
        &s,
        asset,
        SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: plan.target,
            operation: plan.operation.parse().unwrap(),
            arguments: plan.arguments,
            expected_revision: Some(a.document.revision),
            dry_run: false,
        },
        dir,
        "move",
    )
    .await;
    let a = author(&s, asset).await;
    let doc = decode_program(&raw(&a)).unwrap();
    checked(
        &s,
        asset,
        property(
            asset,
            &a,
            "blueprint.library_parameter",
            gain_value(&doc, 2.),
        ),
        dir,
        "gain",
    )
    .await;
    let a = author(&s, asset).await;
    let doc = decode_program(&raw(&a)).unwrap();
    let import = &doc.attachment.inline_definition().unwrap().library_imports[0];
    let input = derive_port_id(
        import.library.namespace,
        &import.library.functions[0].id,
        CallablePortRole::Input,
        "left",
    )
    .unwrap();
    checked(
        &s,
        asset,
        property(
            asset,
            &a,
            "blueprint.library_input",
            override_value(input, SemanticValue::Number(3.)),
        ),
        dir,
        "input",
    )
    .await;
    // Restore the runnable baseline input; gain=2 then produces exactly 8.
    let a = author(&s, asset).await;
    checked(
        &s,
        asset,
        property(
            asset,
            &a,
            "blueprint.library_input",
            override_value(input, SemanticValue::Number(2.)),
        ),
        dir,
        "input-restore",
    )
    .await;
    assert_eq!(
        saved(&s, asset).await.bytes,
        saved_before.bytes,
        "Accepted edits do not silently select Saved"
    );
    let a = author(&s, asset).await;
    let doc = decode_program(&raw(&a)).unwrap();
    let request = property(
        asset,
        &a,
        "blueprint.library_parameter",
        gain_value(&doc, 2.),
    );
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let noop = edit(&s, ProjectCommand::ApplySemanticAction { asset, request }).await;
    assert_eq!(noop.from, noop.to);
    assert!(noop.changes.is_empty());
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    json(&dir.join("noop.json"), &noop);
    let stale = property(
        asset,
        &a,
        "blueprint.title",
        SemanticValue::Text("must reject stale context".into()),
    );
    let conflict = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction {
                asset,
                request: stale,
            },
            "stale SDK cursor".into(),
            s.current_project_revision().unwrap(),
            ProjectEditCursor {
                session: cursor.session,
                seq: cursor.seq - 1,
            },
        )
        .await
        .unwrap();
    assert_eq!(conflict.status, ProjectSessionEditStatus::Conflict);
    assert_eq!(raw(&author(&s, asset).await), raw(&a));
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    json(&dir.join("conflict.json"), &conflict);
    let invalid = property(
        asset,
        &a,
        "blueprint.library_parameter",
        gain_value(&doc, 9.),
    );
    let invalid = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction {
                asset,
                request: invalid,
            },
            "invalid gain".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap();
    assert_eq!(invalid.status, ProjectSessionEditStatus::Rejected);
    assert_eq!(raw(&author(&s, asset).await), raw(&a));
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    json(&dir.join("invalid-gain.json"), &invalid);
    let bytes = preserve(&s, asset).await;
    invariants(&before, &bytes);
    json(
        &dir.join("handoff.json"),
        &serde_json::json!({"parent_pid":std::process::id(),"asset":asset,"author":bytes,
        "saved":saved(&s,asset).await.bytes,"cursor":s.edit_cursor().unwrap(),"history":s.history_state().unwrap(),"project_revision":s.current_project_revision().unwrap(),
        "run_handoff":{"project":dir.join("sdk.cell"),"expected_console_gain_1":"SDK affine=4","expected_console_gain_2":"SDK affine=8","current_gain":2,"runtime_executed":false}}),
    );
    drop(s);
    drop(p);
    json(
        &dir.join("parent-released.json"),
        &serde_json::json!({"pid":std::process::id(),"recovery_flushed":true,"provider_and_session_released":true}),
    );
}

async fn child(dir: &Path) {
    let h: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("handoff.json")).unwrap()).unwrap();
    assert_ne!(
        h["parent_pid"].as_u64().unwrap(),
        u64::from(std::process::id())
    );
    let asset: db::AssetId = serde_json::from_value(h["asset"].clone()).unwrap();
    let bytes: Vec<u8> = serde_json::from_value(h["author"].clone()).unwrap();
    let p = provider(dir);
    let s = p
        .open_project(
            ProjectLocator::DesktopPath(dir.join("sdk.cell")),
            ProjectAccessMode::Writable,
        )
        .await
        .unwrap();
    assert_eq!(raw(&author(&s, asset).await), bytes);
    assert_eq!(saved(&s, asset).await.bytes, bytes);
    assert_eq!(
        s.edit_cursor().unwrap(),
        serde_json::from_value::<ProjectEditCursor>(h["cursor"].clone()).unwrap()
    );
    assert_eq!(
        s.history_state().unwrap(),
        serde_json::from_value::<ProjectHistoryState>(h["history"].clone()).unwrap()
    );
    assert_eq!(
        s.current_project_revision().unwrap(),
        serde_json::from_value::<ProjectRevision>(h["project_revision"].clone()).unwrap()
    );
    let a = author(&s, asset).await;
    let doc = decode_program(&raw(&a)).unwrap();
    checked(
        &s,
        asset,
        property(
            asset,
            &a,
            "blueprint.library_parameter",
            gain_value(&doc, 1.),
        ),
        dir,
        "child-gain",
    )
    .await;
    let final_bytes = preserve(&s, asset).await;
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    drop(s);
    drop(p);
    let p = provider(dir);
    let s = p
        .open_project(
            ProjectLocator::DesktopPath(dir.join("sdk.cell")),
            ProjectAccessMode::Writable,
        )
        .await
        .unwrap();
    assert_eq!(raw(&author(&s, asset).await), final_bytes);
    assert_eq!(saved(&s, asset).await.bytes, final_bytes);
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(s.flush_session_recovery().await.unwrap(), cursor.seq);
    json(
        &dir.join("child-proof.json"),
        &serde_json::json!({"parent_pid":h["parent_pid"],"child_pid":std::process::id(),"final_author":final_bytes,"cursor":cursor,"history":history,
        "second_open_same_child_pid":true,"runtime_executed":false,"current_gain":1}),
    );
}

#[test]
#[ignore = "real SDK archive, Native Reference author lifecycle, exact Saved and new PID; explicit task root required"]
fn generic_sdk_reference_save_new_process() {
    let root = PathBuf::from(
        std::env::var_os("CELL_GENERIC_SDK_ROOT")
            .expect("set CELL_GENERIC_SDK_ROOT under task acceptance directory"),
    );
    assert!(root.starts_with(acceptance_root(Path::new(TASK).join("acceptance"))));
    std::fs::create_dir_all(&root).unwrap();
    let id: ProjectCommandId = SystemIdGenerator.generate();
    let dir = root.join(format!("sdk-{id}"));
    std::fs::create_dir(&dir).unwrap();
    println!("GENERIC_SDK_ARTIFACT {}", dir.display());
    pollster::block_on(parent(&dir));
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "generic_sdk_reference_native_child",
            "--nocapture",
        ])
        .env("CELL_GENERIC_SDK_CHILD", &dir)
        .output()
        .unwrap();
    std::fs::write(dir.join("child.stdout.log"), &output.stdout).unwrap();
    std::fs::write(dir.join("child.stderr.log"), &output.stderr).unwrap();
    assert!(
        output.status.success(),
        "child failed {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let proof: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("child-proof.json")).unwrap()).unwrap();
    println!(
        "GENERIC_SDK_NEW_PID parent={} child={}",
        proof["parent_pid"], proof["child_pid"]
    );
}

#[test]
#[ignore = "subprocess entry: parent provides task directory; missing environment is an explicit failure"]
fn generic_sdk_reference_native_child() {
    let dir = PathBuf::from(
        std::env::var_os("CELL_GENERIC_SDK_CHILD")
            .expect("parent must provide CELL_GENERIC_SDK_CHILD"),
    );
    assert!(dir.starts_with(acceptance_root(Path::new(TASK).join("acceptance"))));
    pollster::block_on(child(&dir));
}

const G2_TASK: &str = "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-g2-20261101";
fn g2_request(
    asset: db::AssetId,
    author: &ProjectAuthorDocument,
    entry: LibraryCatalogEntry,
) -> SemanticActionRequest {
    let bytes = raw(author);
    let doc = decode_program(&bytes).unwrap();
    let (_, editor) = prepared_adapter().decode_graph(&bytes, None).unwrap();
    let plan = author_commands::BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        target(&doc),
        &editor,
        BlueprintEditKind::CreateLibraryCall {
            entry,
            position: math::Vec2::new(280., 80.),
        },
    )
    .unwrap()
    .unwrap();
    SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: plan.target,
        operation: plan.operation.parse().unwrap(),
        arguments: plan.arguments,
        expected_revision: Some(author.document.revision),
        dry_run: false,
    }
}
fn g2_receipt_records(
    asset: db::AssetId,
    before: &ProjectAuthorDocument,
    after: &ProjectAuthorDocument,
    created: &NodeData,
    result: &ProjectSessionEditResult,
) {
    let old = decode_program(&raw(before)).unwrap();
    let new = decode_program(&raw(after)).unwrap();
    let adapter = prepared_adapter();
    let old_snapshot = adapter
        .author_snapshot(asset, &raw(before), before.document.revision)
        .unwrap();
    let new_snapshot = adapter
        .author_snapshot(asset, &raw(after), after.document.revision)
        .unwrap();
    let diff = receipt_diff(result, asset);
    if old.attachment.inline_definition().unwrap().library_imports
        != new.attachment.inline_definition().unwrap().library_imports
    {
        assert_complete_diff(
            diff,
            &diff_complete_snapshots(&old_snapshot, &new_snapshot).unwrap(),
        );
        assert!(
            serde_json::to_string(diff)
                .unwrap()
                .contains("behavior.attachment_record"),
            "first metadata change uses complete resource candidate"
        );
    } else {
        let text = serde_json::to_string(diff).unwrap();
        assert!(
            !text.contains("behavior.graph_record") && !text.contains("behavior.attachment_record"),
            "same callable must retain local NodeInsert receipt"
        );
        let graph = target(&new);
        let mut refs = vec![node_semantic_ref(asset.into_raw(), graph, created.id)];
        refs.extend(
            created
                .pins
                .iter()
                .map(|pin| pin_semantic_ref(asset.into_raw(), graph, created.id, *pin)),
        );
        assert_eq!(
            diff.changes.len(),
            refs.len() + 4,
            "exact complete new node/Pin family plus three records and graph count"
        );
        for reference in refs {
            let expected = new_snapshot
                .nodes
                .iter()
                .find(|n| n.reference == reference)
                .unwrap();
            assert_eq!(diff.changes.iter().filter(|change|matches!(change,SemanticChange::NodeAdded{node} if node.as_ref()==expected)).count(),1);
        }
        let mut reconstructed = old.clone();
        let data = &mut reconstructed
            .attachment
            .inline_definition_mut()
            .unwrap()
            .graphs
            .iter_mut()
            .find(|g| g.id == new.main_graph)
            .unwrap()
            .data;
        for property in [
            "behavior.node_record",
            "behavior.node_presentation",
            "behavior.node_order_anchor",
        ] {
            let values: Vec<_> = diff
                .changes
                .iter()
                .filter_map(|change| match change {
                    SemanticChange::PropertyChanged {
                        property: name,
                        before: None,
                        after: Some(SemanticValue::Text(text)),
                        ..
                    } if name.as_str() == property => Some(text),
                    _ => None,
                })
                .collect();
            assert_eq!(values.len(), 1);
            match property {
                "behavior.node_record" => data.nodes.push(serde_json::from_str(values[0]).unwrap()),
                "behavior.node_presentation" => {
                    let presentation: Option<NodePresentation> =
                        serde_json::from_str(values[0]).unwrap();
                    if let Some(p) = presentation {
                        data.presentation.nodes.insert(created.id, p);
                    }
                }
                _ => {
                    let anchor: serde_json::Value = serde_json::from_str(values[0]).unwrap();
                    assert_eq!(
                        anchor["previous"],
                        serde_json::to_value(
                            old.attachment
                                .inline_definition()
                                .unwrap()
                                .graph(old.main_graph)
                                .unwrap()
                                .nodes
                                .last()
                                .unwrap()
                                .id
                        )
                        .unwrap()
                    );
                    assert!(anchor["next"].is_null());
                }
            }
        }
        assert_eq!(
            encode_program(&reconstructed).unwrap(),
            raw(after),
            "local records alone reconstruct the exact complete author"
        );
    }
}
async fn g2_create_checked(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    entry: LibraryCatalogEntry,
    dir: &Path,
    label: &str,
) {
    let before = author(s, asset).await;
    let b = decode_program(&raw(&before)).unwrap();
    let history = s.history_state().unwrap();
    let request = g2_request(asset, &before, entry);
    // Independent read-oracle reservation; this materialized source grants no
    // credit to the actual command. Author read DTOs intentionally lack the
    // session's indexed Working root, so never silently skip diagnostics.
    {
        let adapter = prepared_adapter();
        let body = raw(&before);
        let mut budget = OracleBudget::default();
        let upper = adapter
            .working_state_open_upper_bound(asset, &body, &mut budget)
            .unwrap()
            .unwrap();
        budget
            .reserve(upper.work_units, upper.staged_bytes, upper.resident_bytes)
            .unwrap();
        let source = adapter.open_working_state(asset, &body).unwrap().unwrap();
        let wire = serde_json::to_vec(&request).unwrap().len() as u64;
        println!(
            "G2_ADMISSION_ORACLE label={label} encoded={} retained={:?} typed={:?} resource={:?}",
            source.encoded_size_upper_bound(),
            source.retained_root_upper_bound(),
            adapter
                .typed_action_upper_bound(
                    asset,
                    source.as_ref(),
                    before.document.revision,
                    &request,
                    wire
                )
                .unwrap(),
            adapter
                .resource_action_upper_bound(source.as_ref(), &request, wire)
                .unwrap()
        );
    }
    let result = edit(
        s,
        ProjectCommand::ApplySemanticAction {
            asset,
            request: request.clone(),
        },
    )
    .await;
    assert_eq!(result.to.seq, result.from.seq + 1);
    assert_eq!(result.history.undo_len, history.undo_len + 1);
    let after = author(s, asset).await;
    let a = decode_program(&raw(&after)).unwrap();
    let bd = b.attachment.inline_definition().unwrap();
    let ad = a.attachment.inline_definition().unwrap();
    assert_eq!(
        ad.graph(a.main_graph).unwrap().nodes.len(),
        bd.graph(b.main_graph).unwrap().nodes.len() + 1
    );
    assert!(!ad.library_imports.is_empty());
    let created = ad.graph(a.main_graph).unwrap().nodes.last().unwrap();
    assert_eq!(created.template, NodeTemplate::LibraryCall);
    assert_eq!(
        blueprint_definition::node_signature(ad, a.main_graph, created, &[]).unwrap(),
        created.dynamic_pins
    );
    assert_eq!(created.pins.len(), created.dynamic_pins.len());
    assert!(!created.pins.is_empty());
    for graph in &bd.graphs {
        for node in &graph.data.nodes {
            assert_eq!(
                node,
                ad.graph(graph.id)
                    .unwrap()
                    .nodes
                    .iter()
                    .find(|n| n.id == node.id)
                    .unwrap()
            );
        }
    }
    g2_receipt_records(asset, &before, &after, created, &result);
    let undo = edit(s, ProjectCommand::Undo).await;
    assert_eq!(raw(&author(s, asset).await), raw(&before));
    let reverse = receipt_diff(&undo, asset);
    let redo = edit(s, ProjectCommand::Redo).await;
    assert_eq!(raw(&author(s, asset).await), raw(&after));
    assert_complete_diff(receipt_diff(&redo, asset), receipt_diff(&result, asset));
    assert!(!reverse.changes.is_empty());
    json(
        &dir.join(format!("g2-{label}.json")),
        &serde_json::json!({"request":request,"result":result,"undo":undo,"redo":redo,
        "created":created,"before":raw(&before),"after":raw(&after),"source":"formal blueprint.library_call_create, original empty Program, no caller import"}),
    );
}
async fn g2_second_source(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    affine_source: blueprint_definition::LibraryPackageSource,
    dir: &Path,
) {
    let archive = std::fs::read("/Volumes/App/codex/cell-blueprint-storage-700-20261030/s5-sdk-fixtures-20261101/second/signal.cellfn").unwrap();
    assert_eq!(archive.len(), 160829);
    assert_eq!(
        db::BlobId::for_bytes(&archive).hex(),
        "4eff945122213dea8e9602cfca5bfed354d87aefb45eb1fd00aa10e567406313"
    );
    let descriptor = FunctionPackageDocument::from_archive(&archive).unwrap();
    let original = raw(&author(s, asset).await);
    let package = prepare_function_package_import_retained(
        s.as_ref(),
        &archive,
        ProjectEntryRef::Project {
            id: s.manifest().project_id,
        },
        db::AssetPath::new("Signal.cellfunclib").unwrap(),
        "Second external SDK with two functions".into(),
        s.current_project_revision().unwrap(),
        OperationContext::default(),
    )
    .await
    .unwrap();
    let identity = *package
        .prepared
        .preview()
        .imported_assets
        .values()
        .next()
        .unwrap();
    let result = s.apply_prepared(package.prepared).await.unwrap();
    assert_eq!(
        result.status,
        ProjectCommandStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
    preserve(s, asset).await;
    assert_eq!(
        raw(&author(s, asset).await),
        original,
        "second package import cannot manufacture caller nodes"
    );
    let source = blueprint_definition::LibraryPackageSource {
        project: s.manifest().project_id.into_raw(),
        asset: identity.asset.into_raw(),
        revision: saved(s, identity.asset).await.revision.into_raw(),
    };
    let entries = descriptor.catalog_entries(source).unwrap();
    assert_eq!(entries.len(), 2);
    let first = entries
        .iter()
        .find(|e| e.reference.identity.function_id == "piecewise_soft_limit")
        .unwrap()
        .clone();
    let second = entries
        .iter()
        .find(|e| e.reference.identity.function_id == "threshold_reached")
        .unwrap()
        .clone();
    g2_create_checked(s, asset, first, dir, "second-source-first").await;
    g2_create_checked(s, asset, second.clone(), dir, "same-import-new-callable").await;
    g2_create_checked(s, asset, second.clone(), dir, "second-callable-repeat").await;
    let current = author(s, asset).await;
    let doc = decode_program(&raw(&current)).unwrap();
    let imports = &doc.attachment.inline_definition().unwrap().library_imports;
    assert_eq!(imports.len(), 2);
    assert_ne!(imports[0].id, imports[1].id);
    assert_ne!(
        imports[0].source_key().unwrap(),
        imports[1].source_key().unwrap()
    );
    assert!(
        imports
            .iter()
            .any(|i| i.package_source == Some(affine_source) && i.callables.len() == 1)
    );
    assert!(
        imports
            .iter()
            .any(|i| i.package_source == Some(source) && i.callables.len() == 2)
    );
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let mut wrong = second;
    wrong.package_source = Some(affine_source);
    let rejection = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction {
                asset,
                request: g2_request(asset, &current, wrong),
            },
            "Reject second library under affine descriptor".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap();
    assert_eq!(rejection.status, ProjectSessionEditStatus::Rejected);
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(raw(&author(s, asset).await), raw(&current));
    json(
        &dir.join("g2-second-source-proof.json"),
        &serde_json::json!({"source":source,"affine_source":affine_source,"imports":imports,"wrong_source_rejection":rejection}),
    );
}

async fn g2_package_only_seed(
    dir: &Path,
) -> (
    ProjectStoreProviderHandle,
    ProjectSessionHandle,
    db::AssetId,
    LibraryCatalogEntry,
    blueprint_definition::LibraryPackageSource,
) {
    let p = provider(dir);
    let s = ProjectLifecycleCommands::trusted_local(p.as_ref())
        .execute(ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: "Formal SDK creation G2".into(),
                locator: Some(ProjectLocator::DesktopPath(dir.join("sdk.cell"))),
            },
            PROFILE.into(),
        ))
        .await
        .into_session()
        .unwrap();
    let asset = *s.current_catalog().unwrap().assets.keys().next().unwrap();
    let empty = raw(&author(&s, asset).await);
    assert!(
        decode_program(&empty)
            .unwrap()
            .attachment
            .inline_definition()
            .unwrap()
            .library_imports
            .is_empty()
    );
    let archive = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/g2-sdk/affine.cellfn"),
    )
    .unwrap();
    let descriptor = FunctionPackageDocument::from_archive(&archive).unwrap();
    let package = prepare_function_package_import_retained(
        s.as_ref(),
        &archive,
        ProjectEntryRef::Project {
            id: s.manifest().project_id,
        },
        db::AssetPath::new("Original.cellfunclib").unwrap(),
        "G2 external affine SDK".into(),
        s.current_project_revision().unwrap(),
        OperationContext::default(),
    )
    .await
    .unwrap();
    let imported = *package
        .prepared
        .preview()
        .imported_assets
        .values()
        .next()
        .unwrap();
    let r = s.apply_prepared(package.prepared).await.unwrap();
    assert_eq!(
        r.status,
        ProjectCommandStatus::AcceptedInSession,
        "{:?}",
        r.diagnostics
    );
    preserve(&s, asset).await;
    let package_saved = saved(&s, imported.asset).await;
    assert_eq!(
        raw(&author(&s, asset).await),
        empty,
        "package import cannot manufacture a caller graph"
    );
    let source = blueprint_definition::LibraryPackageSource {
        project: s.manifest().project_id.into_raw(),
        asset: imported.asset.into_raw(),
        revision: package_saved.revision.into_raw(),
    };
    let entry = descriptor
        .catalog_entries(source)
        .unwrap()
        .into_iter()
        .find(|e| e.reference.identity.function_id == "affine_mix")
        .unwrap();
    (p, s, asset, entry, source)
}

async fn g2_parent(dir: &Path) {
    let (p, s, asset, entry, source) = g2_package_only_seed(dir).await;
    g2_create_checked(&s, asset, entry.clone(), dir, "first").await;
    g2_create_checked(&s, asset, entry.clone(), dir, "repeat").await;
    // A changed exact implementation under the same package source must be
    // rejected atomically, even though the author already retains the import.
    let before = author(&s, asset).await;
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let mut bad = g2_request(asset, &before, entry.clone());
    let mut reference = entry.reference.clone();
    if let ImplementationRef::Wasm { module_digest, .. } = &mut reference.implementation {
        *module_digest = "0".repeat(64);
    }
    bad.arguments.insert(
        "blueprint.callable_ref".parse().unwrap(),
        SemanticValue::Text(serde_json::to_string(&reference).unwrap()),
    );
    let rejection = s
        .accept_session_edit(
            SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction {
                asset,
                request: bad,
            },
            "G2 reject changed module".into(),
            s.current_project_revision().unwrap(),
            cursor,
        )
        .await
        .unwrap();
    assert_eq!(rejection.status, ProjectSessionEditStatus::Rejected);
    assert_eq!(raw(&author(&s, asset).await), raw(&before));
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    json(&dir.join("g2-invalid-module.json"), &rejection);
    g2_second_source(&s, asset, source, dir).await;
    let bytes = preserve(&s, asset).await;
    json(
        &dir.join("g2-handoff.json"),
        &serde_json::json!({"parent_pid":std::process::id(),"asset":asset,"author":bytes,
        "cursor":s.edit_cursor().unwrap(),"history":s.history_state().unwrap(),"package_source":source}),
    );
    drop(s);
    drop(p);
}
async fn g2_child(dir: &Path) {
    let h: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("g2-handoff.json")).unwrap()).unwrap();
    assert_ne!(
        h["parent_pid"].as_u64().unwrap(),
        u64::from(std::process::id())
    );
    let p = provider(dir);
    let s = p
        .open_project(
            ProjectLocator::DesktopPath(dir.join("sdk.cell")),
            ProjectAccessMode::Writable,
        )
        .await
        .unwrap();
    let asset: db::AssetId = serde_json::from_value(h["asset"].clone()).unwrap();
    let bytes: Vec<u8> = serde_json::from_value(h["author"].clone()).unwrap();
    assert_eq!(raw(&author(&s, asset).await), bytes);
    assert_eq!(saved(&s, asset).await.bytes, bytes);
    let source: blueprint_definition::LibraryPackageSource =
        serde_json::from_value(h["package_source"].clone()).unwrap();
    let package_asset = db::AssetId::from_raw(source.asset);
    let descriptor =
        decode_function_package_document(&saved(&s, package_asset).await.bytes).unwrap();
    let entry = descriptor
        .catalog_entries(source)
        .unwrap()
        .into_iter()
        .find(|e| e.reference.identity.function_id == "affine_mix")
        .unwrap();
    g2_create_checked(&s, asset, entry, dir, "cold-continue").await;
    preserve(&s, asset).await;
    json(
        &dir.join("g2-child-proof.json"),
        &serde_json::json!({"parent_pid":h["parent_pid"],"child_pid":std::process::id(),"asset":asset,"author":raw(&author(&s,asset).await),"saved":saved(&s,asset).await.bytes}),
    );
}
#[test]
#[ignore = "formal external SDK create/save/new PID; explicit G2 task directory required"]
fn g2_formal_sdk_create_save_new_process() {
    let root = PathBuf::from(std::env::var_os("CELL_G2_SDK_ROOT").expect("CELL_G2_SDK_ROOT"));
    assert!(root.starts_with(acceptance_root(G2_TASK)));
    std::fs::create_dir_all(&root).unwrap();
    let id: ProjectCommandId = SystemIdGenerator.generate();
    let dir = root.join(format!("g2-{id}"));
    std::fs::create_dir(&dir).unwrap();
    println!("G2_FORMAL_SDK_ARTIFACT {}", dir.display());
    pollster::block_on(g2_parent(&dir));
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "g2_formal_sdk_native_child",
            "--nocapture",
        ])
        .env("CELL_G2_SDK_CHILD", &dir)
        .output()
        .unwrap();
    std::fs::write(dir.join("g2-child.stdout.log"), &output.stdout).unwrap();
    std::fs::write(dir.join("g2-child.stderr.log"), &output.stderr).unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
#[test]
#[ignore = "G2 subprocess entry"]
fn g2_formal_sdk_native_child() {
    let dir = PathBuf::from(std::env::var_os("CELL_G2_SDK_CHILD").expect("CELL_G2_SDK_CHILD"));
    assert!(dir.starts_with(acceptance_root(G2_TASK)));
    pollster::block_on(g2_child(&dir));
}

#[test]
#[ignore = "closed package-only empty Program seed for actual GUI palette acceptance"]
fn g2_package_only_gui_seed() {
    let root =
        PathBuf::from(std::env::var_os("CELL_G2_GUI_SEED_ROOT").expect("CELL_G2_GUI_SEED_ROOT"));
    assert!(root.starts_with(acceptance_root(G2_TASK)));
    std::fs::create_dir_all(&root).unwrap();
    let id: ProjectCommandId = SystemIdGenerator.generate();
    let dir = root.join(format!("package-only-{id}"));
    std::fs::create_dir(&dir).unwrap();
    pollster::block_on(async {
        let (p, s, asset, _entry, source) = g2_package_only_seed(&dir).await;
        let author_document = author(&s, asset).await;
        let saved_document = saved(&s, asset).await;
        let bytes = raw(&author_document);
        assert_eq!(saved_document.bytes, bytes);
        let document = decode_program(&bytes).unwrap();
        let definition = document.attachment.inline_definition().unwrap();
        assert!(definition.library_imports.is_empty());
        assert!(
            definition
                .graphs
                .iter()
                .flat_map(|g| &g.data.nodes)
                .all(|n| n.template != NodeTemplate::LibraryCall)
        );
        let project = s.manifest().project_id;
        let cursor = s.edit_cursor().unwrap();
        let history = s.history_state().unwrap();
        assert!(s.session_is_fully_published(project, cursor).unwrap());
        assert_eq!(s.flush_session_recovery().await.unwrap(), cursor.seq);
        json(
            &dir.join("package-only-seed.json"),
            &serde_json::json!({"pid":std::process::id(),"project":project,"asset":asset,"source":source,
            "project_path":dir.join("sdk.cell"),"author":bytes,"saved":saved_document.bytes,"cursor":cursor,"history":history,
            "library_imports":0,"library_call_nodes":0,"seed_creation":"formal Provider create + package-only sealed import + Preserve/flush; no caller graph import"}),
        );
        drop(s);
        drop(p);
        // Independently reopen the persisted Saved project after releasing its
        // writer. The subsequent GUI receives this closed seed, never a live copy.
        let cold = provider(&dir);
        let reopened = cold
            .open_project(
                ProjectLocator::DesktopPath(dir.join("sdk.cell")),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        assert_eq!(raw(&author(&reopened, asset).await), bytes);
        assert_eq!(reopened.edit_cursor().unwrap(), cursor);
        assert_eq!(reopened.history_state().unwrap(), history);
        drop(reopened);
        drop(cold);
        json(
            &dir.join("package-only-seed-released.json"),
            &serde_json::json!({"pid":std::process::id(),"project":project,
            "writer_released":true,"independent_readonly_reopen_verified":true,"all_provider_handles_dropped":true,"blueprint_has_library_calls":false}),
        );
    });
    println!(
        "G2_PACKAGE_ONLY_GUI_SEED {}",
        dir.join("sdk.cell").display()
    );
}

#[test]
#[ignore = "read-only retry of an existing closed G2 SDK project; no author writes"]
fn g2_readonly_cold_diagnostic() {
    let dir =
        PathBuf::from(std::env::var_os("CELL_G2_READONLY_ROOT").expect("CELL_G2_READONLY_ROOT"));
    assert!(dir.starts_with(acceptance_root(G2_TASK)));
    pollster::block_on(async {
        let handoff: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join("g2-handoff.json")).unwrap()).unwrap();
        let asset: db::AssetId = serde_json::from_value(handoff["asset"].clone()).unwrap();
        let expected: Vec<u8> = serde_json::from_value(handoff["author"].clone()).unwrap();
        let p = provider(&dir);
        let s = p
            .open_project(
                ProjectLocator::DesktopPath(dir.join("sdk.cell")),
                ProjectAccessMode::ReadOnly,
            )
            .await
            .unwrap();
        assert_eq!(raw(&author(&s, asset).await), expected);
        assert_eq!(saved(&s, asset).await.bytes, expected);
        assert_eq!(
            s.edit_cursor().unwrap(),
            serde_json::from_value::<ProjectEditCursor>(handoff["cursor"].clone()).unwrap()
        );
        assert_eq!(
            s.history_state().unwrap(),
            serde_json::from_value::<ProjectHistoryState>(handoff["history"].clone()).unwrap()
        );
        println!(
            "G2_READONLY_COLD_VERIFIED project={} asset={} bytes={} no_author_commands=true",
            s.manifest().project_id,
            asset,
            expected.len()
        );
        drop(s);
        drop(p);
    });
}
