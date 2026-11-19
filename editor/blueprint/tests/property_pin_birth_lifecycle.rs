//! Native Program PropertyTopology6 birth matrix through real Project Commands.
//! Initial connected/routed seeds are explicit trusted templates. Child recovery
//! uses a true new PID; this does not claim an empty OS disk cache.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};
const ROOT: &str =
    "/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1c-20261101/qa/property-birth";
const PROFILE: &str = "qa.s1c.property-birth-matrix.v1";
const LIMIT: usize = 32 << 20;
struct Seed {
    dynamic: bool,
}
fn seed_node(definition: &BlueprintDefinition, graph: GraphId, mut node: NodeData) -> NodeData {
    node.dynamic_pins = node_signature(definition, graph, &node, &[]).unwrap();
    let ids = NamespacedIdGenerator::new(*node.id.as_raw());
    node.pins = node
        .dynamic_pins
        .iter()
        .map(|pin| ids.derive(format!("seed/pin/{}", pin.id)))
        .collect();
    node
}
impl ProjectCreationTemplate for Seed {
    fn profile_id(&self) -> &'static str {
        PROFILE
    }
    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        vec![ProjectTemplateAsset {
            kind: db::AssetKind::Blueprint,
            path: db::AssetPath::new("Graphs/Birth.bp").unwrap(),
            display_name: "Property birth".into(),
        }]
    }
    fn domain_adapters(&self) -> Vec<Arc<dyn ProjectDomainAdapter>> {
        vec![Arc::new(BlueprintProjectAdapter::new())]
    }
    fn create_document(
        &self,
        index: usize,
        asset: db::AssetId,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        assert_eq!(index, 0);
        let adapter = BlueprintProjectAdapter::new();
        let mut doc = decode_program(&adapter.create_document(asset)?).unwrap();
        let graph = doc.main_graph;
        let ids = NamespacedIdGenerator::new(*asset.as_raw());
        let definition = doc.attachment.inline_definition_mut().unwrap();
        let (node, other, from, to) = if self.dynamic {
            let ty = ids.derive("array-type");
            definition.types.push(TypeDeclaration {
                id: ty,
                name: "Numbers".into(),
                body: TypeDeclarationKind::Array {
                    element: PinType::Number,
                    element_numeric: None,
                    max_items: 256,
                },
            });
            let mut make = NodeData::new(ids.derive("edited-node"), NodeTemplate::ArrayMake);
            make.property = NodeProperty::Collection(CollectionProperty {
                ty: Some(PinType::NamedType(ty)),
                count: 1,
                ..Default::default()
            });
            let make = seed_node(definition, graph, make);
            let mut get = NodeData::new(ids.derive("other-node"), NodeTemplate::ArrayGet);
            get.property = NodeProperty::Collection(CollectionProperty {
                ty: Some(PinType::NamedType(ty)),
                ..Default::default()
            });
            let get = seed_node(definition, graph, get);
            let from = (make.id, *make.pins.last().unwrap());
            let to = (get.id, get.pins[0]);
            (make, get, from, to)
        } else {
            let format = NodeData::new(ids.derive("edited-node"), NodeTemplate::FormatText);
            let number = NodeData::new(ids.derive("other-node"), NodeTemplate::Float);
            let from = (number.id, number.pins[0]);
            let to = (format.id, format.pins[1]);
            (format, number, from, to)
        };
        let data = &mut definition
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data;
        data.push_node(node, [240., 0.]);
        data.push_node(other, [0., 180.]);
        let edge = ConnectionData {
            from_node: from.0,
            from_pin: from.1,
            to_node: to.0,
            to_pin: to.1,
        };
        data.connections.push(edge.clone());
        let route = ids.derive("route");
        data.presentation.routes.insert(
            route,
            WireRoute {
                id: route,
                connection: edge,
                points: vec![[-0., 12.5], [221., -0.]],
                name: Some("birth route \"字\"".into()),
            },
        );
        let bytes = encode_program(&doc).unwrap();
        adapter.validate_document(&bytes)?;
        Ok(bytes)
    }
}
fn provider(directory: &Path, dynamic: bool) -> ProjectStoreProviderHandle {
    let p: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(directory.join("user-state")),
    );
    p.register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    p.register_creation_template(Arc::new(Seed { dynamic }))
        .unwrap();
    p
}
async fn author(session: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
    session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.current_project_revision().unwrap(),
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
async fn saved(s: &ProjectSessionHandle, a: db::AssetId) -> ProjectSavedAuthorDocument {
    let revision = s.current_catalog().unwrap().assets[&a]
        .current_revision
        .unwrap();
    s.read_saved_author_document(
        ProjectSavedAuthorDocumentRequest {
            project: s.manifest().project_id,
            asset: a,
            revision,
            expected_project_revision: s.current_project_revision().unwrap(),
            max_bytes: LIMIT as u64,
        },
        OperationContext::default(),
    )
    .await
    .unwrap()
}
fn saved_json(s: &ProjectSavedAuthorDocument) -> serde_json::Value {
    serde_json::json!({"project":s.project,"project_revision":s.project_revision,"asset":s.asset,"revision":s.revision,"kind":s.kind,"hash":s.hash,"bytes":s.bytes,"references":s.references})
}
async fn edit(
    s: &ProjectSessionHandle,
    cid: ProjectCommandId,
    c: ProjectCommand,
) -> ProjectSessionEditResult {
    let r = s
        .accept_session_edit(
            cid,
            c,
            "Property birth matrix".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r.status, ProjectSessionEditStatus::AcceptedInSession);
    r
}
async fn preserve(s: &ProjectSessionHandle, asset: db::AssetId, bytes: &[u8]) {
    let p = s
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Project,
            ProjectSessionSaveHistory::Preserve,
            "Property birth Preserve".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    let r = s.apply_prepared_session_save(p).await.unwrap();
    assert_eq!(r.command.status, ProjectCommandStatus::Applied);
    assert_eq!(raw(&author(s, asset).await), bytes);
    assert_eq!(saved(s, asset).await.bytes, bytes);
    assert_eq!(
        s.flush_session_recovery().await.unwrap(),
        s.edit_cursor().unwrap().seq
    );
}
fn edited(doc: &BlueprintProgramDocument, dynamic: bool) -> &NodeData {
    doc.attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| {
            n.template
                == if dynamic {
                    NodeTemplate::ArrayMake
                } else {
                    NodeTemplate::FormatText
                }
        })
        .unwrap()
}
fn growth(before: &[u8], after: &[u8], dynamic: bool) -> Vec<BlueprintPinId> {
    let b = decode_program(before).unwrap();
    let a = decode_program(after).unwrap();
    let old = edited(&b, dynamic);
    let new = edited(&a, dynamic);
    assert_eq!(old.id, new.id);
    assert_eq!(
        new.pins
            .iter()
            .filter(|p| old.pins.contains(p))
            .copied()
            .collect::<Vec<_>>(),
        old.pins
    );
    let fresh = new
        .pins
        .iter()
        .filter(|p| !old.pins.contains(p))
        .copied()
        .collect::<Vec<_>>();
    assert_eq!(fresh.len(), 1);
    let mut expected = a.clone();
    let g = expected.main_graph;
    let d = expected
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g1| g1.id == g)
        .unwrap();
    d.data
        .nodes
        .iter_mut()
        .find(|n| n.id == old.id)
        .unwrap()
        .clone_from(old);
    let old_presentation = b
        .attachment
        .inline_definition()
        .unwrap()
        .graph(g)
        .unwrap()
        .presentation
        .nodes[&old.id]
        .clone();
    d.data.presentation.nodes.insert(old.id, old_presentation);
    assert_eq!(
        encode_program(&expected).unwrap(),
        before,
        "all other nodes/IDs/edges/routes/order and declarations stay exact"
    );
    fresh
}
fn request(
    asset: db::AssetId,
    doc: &BlueprintProgramDocument,
    revision: u64,
    dynamic: bool,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: node_semantic_ref(
            asset.into_raw(),
            GraphTarget::Definition {
                definition: doc.attachment.inline_definition().unwrap().id,
                graph: doc.main_graph,
            },
            edited(doc, dynamic).id,
        ),
        operation: "blueprint.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.property_name".parse().unwrap(),
                SemanticValue::Text(
                    if dynamic {
                        "blueprint.collection_count"
                    } else {
                        "blueprint.arguments"
                    }
                    .into(),
                ),
            ),
            (
                "blueprint.property_value".parse().unwrap(),
                if dynamic {
                    SemanticValue::Integer(2)
                } else {
                    SemanticValue::Number(2.)
                },
            ),
        ]),
        expected_revision: Some(revision),
        dry_run: false,
    }
}
async fn create(
    directory: &Path,
    dynamic: bool,
) -> (
    ProjectStoreProviderHandle,
    ProjectSessionHandle,
    db::AssetId,
) {
    let p = provider(directory, dynamic);
    let result = ProjectLifecycleCommands::trusted_local(p.as_ref())
        .execute(ProjectLifecycleRequest::create_with_profile(
            ProjectCreateRequest {
                name: "Property birth process matrix".into(),
                locator: Some(ProjectLocator::DesktopPath(directory.join("birth.cell"))),
            },
            PROFILE.into(),
        ))
        .await;
    let s = match result.outcome {
        ProjectLifecycleOutcome::Created(s) => s,
        _ => panic!("formal current-format creation failed"),
    };
    let a = *s.current_catalog().unwrap().assets.keys().next().unwrap();
    (p, s, a)
}
async fn parent(directory: &Path, dynamic: bool) {
    let (p, s, asset) = create(directory, dynamic).await;
    let initial = author(&s, asset).await;
    let baseline = raw(&initial);
    let doc = decode_program(&baseline).unwrap();
    let req = request(asset, &doc, initial.document.revision, dynamic);
    let cid = SystemIdGenerator.generate();
    let first = edit(
        &s,
        cid,
        ProjectCommand::ApplySemanticAction {
            asset,
            request: req.clone(),
        },
    )
    .await;
    assert_eq!(first.to.seq, first.from.seq + 1);
    let a = raw(&author(&s, asset).await);
    let pins_a = growth(&baseline, &a, dynamic);
    edit(&s, SystemIdGenerator.generate(), ProjectCommand::Undo).await;
    assert_eq!(raw(&author(&s, asset).await), baseline);
    edit(&s, SystemIdGenerator.generate(), ProjectCommand::Redo).await;
    assert_eq!(raw(&author(&s, asset).await), a);
    edit(&s, SystemIdGenerator.generate(), ProjectCommand::Undo).await;
    assert_eq!(raw(&author(&s, asset).await), baseline);
    // Save the actual A state first, then exact baseline after Undo, retaining
    // the same original history/redo. This gives child an independent Saved row.
    edit(&s, SystemIdGenerator.generate(), ProjectCommand::Redo).await;
    preserve(&s, asset, &a).await;
    edit(&s, SystemIdGenerator.generate(), ProjectCommand::Undo).await;
    preserve(&s, asset, &baseline).await;
    let current = author(&s, asset).await;
    assert_eq!(current.document.revision, initial.document.revision);
    let handoff = serde_json::json!({"parent_pid":std::process::id(),"dynamic":dynamic,"asset":asset,"baseline":baseline,"original_request":req,"original_cid":cid,"pins_a":pins_a,"cursor":s.edit_cursor().unwrap(),"history":s.history_state().unwrap(),"saved":saved_json(&saved(&s,asset).await),"project_revision":s.current_project_revision().unwrap()});
    std::fs::write(
        directory.join("handoff.json"),
        serde_json::to_vec_pretty(&handoff).unwrap(),
    )
    .unwrap();
    drop(s);
    drop(p);
}
async fn child(directory: &Path) {
    let h: serde_json::Value =
        serde_json::from_slice(&std::fs::read(directory.join("handoff.json")).unwrap()).unwrap();
    let dynamic = h["dynamic"].as_bool().unwrap();
    assert_ne!(
        h["parent_pid"].as_u64().unwrap(),
        u64::from(std::process::id())
    );
    let asset: db::AssetId = serde_json::from_value(h["asset"].clone()).unwrap();
    let baseline: Vec<u8> = serde_json::from_value(h["baseline"].clone()).unwrap();
    let req: SemanticActionRequest = serde_json::from_value(h["original_request"].clone()).unwrap();
    let pins_a: Vec<BlueprintPinId> = serde_json::from_value(h["pins_a"].clone()).unwrap();
    let p = provider(directory, dynamic);
    let s = p
        .open_project(
            ProjectLocator::DesktopPath(directory.join("birth.cell")),
            ProjectAccessMode::Writable,
        )
        .await
        .unwrap();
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
    let before = author(&s, asset).await;
    assert_eq!(raw(&before), baseline);
    assert_eq!(Some(before.document.revision), req.expected_revision);
    assert_eq!(saved_json(&saved(&s, asset).await), h["saved"]);
    let cid = SystemIdGenerator.generate();
    assert_ne!(serde_json::to_value(cid).unwrap(), h["original_cid"]);
    edit(
        &s,
        cid,
        ProjectCommand::ApplySemanticAction {
            asset,
            request: req.clone(),
        },
    )
    .await;
    let b = raw(&author(&s, asset).await);
    let pins_b = growth(&baseline, &b, dynamic);
    assert!(pins_b.iter().all(|pin| !pins_a.contains(pin)));
    assert_eq!(
        saved_json(&saved(&s, asset).await),
        h["saved"],
        "confirmation does not silently publish Saved"
    );
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let before_noop = author(&s, asset).await;
    let mut same = req.clone();
    same.request_id = SystemIdGenerator.generate();
    same.expected_revision = Some(before_noop.document.revision);
    let noop = edit(
        &s,
        SystemIdGenerator.generate(),
        ProjectCommand::ApplySemanticAction {
            asset,
            request: same,
        },
    )
    .await;
    assert_eq!(noop.from, noop.to);
    assert!(noop.changes.is_empty());
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    preserve(&s, asset, &b).await;
    let final_cursor = s.edit_cursor().unwrap();
    let final_history = s.history_state().unwrap();
    drop(s);
    drop(p);
    let p = provider(directory, dynamic);
    let s = p
        .open_project(
            ProjectLocator::DesktopPath(directory.join("birth.cell")),
            ProjectAccessMode::Writable,
        )
        .await
        .unwrap();
    assert_eq!(raw(&author(&s, asset).await), b);
    assert_eq!(saved(&s, asset).await.bytes, b);
    assert_eq!(s.edit_cursor().unwrap(), final_cursor);
    assert_eq!(s.history_state().unwrap(), final_history);
    std::fs::write(directory.join("child-proof.json"),serde_json::to_vec_pretty(&serde_json::json!({"parent_pid":h["parent_pid"],"child_pid":std::process::id(),"dynamic":dynamic,"pins_a":pins_a,"pins_b":pins_b,"cursor":final_cursor,"history":final_history,"final_author":b})).unwrap()).unwrap();
}
fn run(dynamic: bool) {
    std::fs::create_dir_all(ROOT).unwrap();
    let id: ProjectCommandId = SystemIdGenerator.generate();
    let d = PathBuf::from(ROOT).join(format!("{}-{id}", if dynamic { "array" } else { "format" }));
    std::fs::create_dir(&d).unwrap();
    println!("PROPERTY_BIRTH_ARTIFACT {}", d.display());
    pollster::block_on(parent(&d, dynamic));
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "property_birth_native_child",
            "--nocapture",
        ])
        .env("CELL_PROPERTY_BIRTH_DIR", &d)
        .output()
        .unwrap();
    std::fs::write(d.join("child.stdout.log"), &output.stdout).unwrap();
    std::fs::write(d.join("child.stderr.log"), &output.stderr).unwrap();
    assert!(
        output.status.success(),
        "child failed {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let proof: serde_json::Value =
        serde_json::from_slice(&std::fs::read(d.join("child-proof.json")).unwrap()).unwrap();
    println!(
        "PROPERTY_BIRTH_NEW_PID parent={} child={} dynamic={dynamic}",
        proof["parent_pid"], proof["child_pid"]
    );
}
#[test]
#[ignore = "formal FormatText birth through true child process"]
fn format_birth_save_new_process_and_branch() {
    run(false);
}
#[test]
#[ignore = "formal typed ArrayMake birth through true child process"]
fn array_birth_save_new_process_and_branch() {
    run(true);
}
#[test]
#[ignore = "subprocess entry, parent supplies task-owned path"]
fn property_birth_native_child() {
    let Some(d) = std::env::var_os("CELL_PROPERTY_BIRTH_DIR") else {
        return;
    };
    let d = PathBuf::from(d);
    assert!(d.starts_with(ROOT));
    pollster::block_on(child(&d));
}

// Hash-valid cold negative: change only one birth cursor, then readdress the
// Delta and its ancestor reference chain without reserializing their JSON.
// Reference-format CAS stores raw envelope bytes; its length and digest both
// describe those bytes, not publication_object_codec's compressed representation.
// The failure must be semantic replay/cause/endpoint validation.
#[derive(Clone, serde::Deserialize)]
struct CasRef {
    role: String,
    version: u32,
    project: db::ProjectId,
    digest: db::BlobId,
    length: u64,
}
fn cas_path(root: &Path, digest: db::BlobId) -> PathBuf {
    let hex = digest.hex();
    root.join(".cell/objects").join(&hex[..2]).join(hex)
}
fn refs(value: &serde_json::Value, out: &mut Vec<CasRef>) {
    match value {
        serde_json::Value::Object(map)
            if map.len() == 5
                && ["role", "version", "project", "digest", "length"]
                    .iter()
                    .all(|k| map.contains_key(*k)) =>
        {
            out.push(serde_json::from_value(value.clone()).unwrap());
        }
        serde_json::Value::Object(map) => {
            for v in map.values() {
                refs(v, out)
            }
        }
        serde_json::Value::Array(values) => {
            for v in values {
                refs(v, out)
            }
        }
        _ => {}
    }
}
fn replace_raw(bytes: &[u8], old: &[u8], new: &[u8], exact: Option<usize>) -> Vec<u8> {
    assert_eq!(old.len(), new.len());
    let positions = bytes
        .windows(old.len())
        .enumerate()
        .filter_map(|(i, b)| (b == old).then_some(i))
        .collect::<Vec<_>>();
    if let Some(n) = exact {
        assert_eq!(positions.len(), n);
    } else {
        assert!(!positions.is_empty());
    }
    let mut result = bytes.to_vec();
    for i in positions {
        result[i..i + new.len()].copy_from_slice(new);
    }
    result
}
fn read_cas(root: &Path, r: &CasRef) -> Vec<u8> {
    let path = cas_path(root, r.digest);
    let bytes =
        db::publication_object_codec::decode(std::fs::read(path).unwrap(), r.digest, 64 << 20)
            .unwrap();
    assert_eq!(bytes.len() as u64, r.length);
    assert_eq!(db::BlobId::for_bytes(&bytes), r.digest);
    bytes
}
fn readdress(bytes: &[u8], old: &CasRef, new: &CasRef) -> Vec<u8> {
    assert_eq!(old.role, new.role);
    assert_eq!(old.version, new.version);
    assert_eq!(old.project, new.project);
    // This fixture changes equal-width seq/digest bytes, so no ancestor length
    // changes. Replace the quoted digest everywhere, including bare commitments
    // such as checkpoint.source_state_digest and HEAD.covered_frame_id.
    assert_eq!(old.length, new.length);
    if bytes.starts_with(b"CELLOB\x01\0") {
        return replace_raw(bytes, old.digest.as_bytes(), new.digest.as_bytes(), None);
    }
    let old = format!("\"{}\"", old.digest);
    let new = format!("\"{}\"", new.digest);
    replace_raw(bytes, old.as_bytes(), new.as_bytes(), None)
}
fn audit_cas(root: &Path, r: &CasRef, seen: &mut BTreeMap<db::BlobId, CasRef>) {
    if let Some(previous) = seen.get(&r.digest) {
        assert_eq!(previous.role, r.role);
        assert_eq!(previous.version, r.version);
        assert_eq!(previous.project, r.project);
        assert_eq!(previous.length, r.length);
        return;
    }
    let bytes = read_cas(root, r);
    seen.insert(r.digest, r.clone());
    if r.role != "raw_body" {
        let value: serde_json::Value =
            cell_project::inspect_packed_object_for_test(&bytes).unwrap();
        assert_eq!(value["role"], r.role);
        assert_eq!(value["version"], r.version);
        assert_eq!(value["project"], serde_json::json!(r.project));
        let mut children = Vec::new();
        refs(&value, &mut children);
        for child in children {
            audit_cas(root, &child, seen);
        }
    }
}
fn recas(
    root: &Path,
    r: &CasRef,
    memo: &mut BTreeMap<db::BlobId, CasRef>,
    changed: &mut usize,
    journal: &mut Vec<serde_json::Value>,
    depth: usize,
) -> CasRef {
    assert!(depth < 128);
    if let Some(r) = memo.get(&r.digest) {
        return r.clone();
    }
    let original = read_cas(root, r);
    let mut bytes = original.clone();
    if r.role != "raw_body" {
        let value: serde_json::Value =
            cell_project::inspect_packed_object_for_test(&original).unwrap();
        assert_eq!(value["role"], r.role);
        assert_eq!(value["version"], r.version);
        assert_eq!(value["project"], serde_json::json!(r.project));
        if r.role == "delta"
            && !value["payload"]["pin_shape"]["birth"].is_null()
            && value["payload"].get("pin_shape").is_some()
        {
            assert_eq!(
                *changed, 0,
                "fixture must expose one original property birth Delta"
            );
            bytes = replace_raw(&bytes, b"\x87\x03seq\x00", b"\x87\x03seq\x09", Some(1));
            let mut expected = value.clone();
            assert_eq!(
                expected["payload"]["pin_shape"]["birth"]["source_cursor"]["seq"],
                0
            );
            expected["payload"]["pin_shape"]["birth"]["source_cursor"]["seq"] =
                serde_json::json!(9);
            assert_eq!(
                cell_project::inspect_packed_object_for_test(&bytes).unwrap(),
                expected
            );
            *changed += 1;
        }
        let mut children = Vec::new();
        refs(&value, &mut children);
        let mut unique = BTreeMap::new();
        for child in children {
            unique.entry(child.digest).or_insert(child);
        }
        for child in unique.values() {
            let next = recas(root, child, memo, changed, journal, depth + 1);
            if next.digest != child.digest {
                bytes = readdress(&bytes, child, &next);
            }
        }
    }
    let mut next = r.clone();
    next.digest = db::BlobId::for_bytes(&bytes);
    next.length = bytes.len() as u64;
    assert_eq!(next.length, r.length);
    if next.digest != r.digest {
        let path = cas_path(root, next.digest);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        if path.exists() {
            assert_eq!(read_cas(root, &next), bytes);
        } else {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&path)
                .unwrap();
            file.write_all(&bytes).unwrap();
        }
        assert_eq!(read_cas(root, &next), bytes);
        journal.push(serde_json::json!({"role":r.role,"old":r.digest,"new":next.digest,"version":r.version,"length":next.length,"stored_length":std::fs::metadata(&path).unwrap().len(),"hash_valid":true}));
    }
    memo.insert(r.digest, next.clone());
    next
}
#[test]
#[ignore = "hash-valid changed birth material must fail original cause/endpoint replay"]
fn property_birth_single_cas_rehash_still_rejects_cold_replay() {
    std::fs::create_dir_all(ROOT).unwrap();
    let id: ProjectCommandId = SystemIdGenerator.generate();
    let directory = PathBuf::from(ROOT).join(format!("cas-negative-{id}"));
    std::fs::create_dir(&directory).unwrap();
    pollster::block_on(parent(&directory, false));
    let project_root = directory.join("birth.cell");
    let head_path = project_root.join(".cell/HEAD.json");
    let original_head = std::fs::read(&head_path).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&original_head).unwrap();
    let mut roots = Vec::new();
    refs(&value, &mut roots);
    let mut memo = BTreeMap::new();
    let mut changed = 0;
    let mut journal = Vec::new();
    let mut head = original_head.clone();
    for r in roots {
        let next = recas(&project_root, &r, &mut memo, &mut changed, &mut journal, 0);
        if next.digest != r.digest {
            head = readdress(&head, &r, &next);
        }
    }
    // The covered WAL digest is a bare commitment rather than an ObjectRef in
    // HEAD, so it may refer to a changed descendant instead of a direct root.
    for (old, next) in &memo {
        if *old != next.digest {
            let old = format!("\"{old}\"");
            if head.windows(old.len()).any(|bytes| bytes == old.as_bytes()) {
                let new = format!("\"{}\"", next.digest);
                head = replace_raw(&head, old.as_bytes(), new.as_bytes(), None);
            }
        }
    }
    assert_eq!(changed, 1);
    assert!(journal.iter().any(|r| r["role"] == "delta"));
    let mut audited = BTreeMap::new();
    let mut rewritten_roots = Vec::new();
    refs(
        &serde_json::from_slice(&head).unwrap(),
        &mut rewritten_roots,
    );
    for r in rewritten_roots {
        audit_cas(&project_root, &r, &mut audited);
    }
    assert!(journal.iter().all(|entry| {
        let digest = serde_json::from_value::<db::BlobId>(entry["new"].clone()).unwrap();
        audited.contains_key(&digest) && entry["length"] == entry["stored_length"]
    }));
    std::fs::write(directory.join("original-HEAD.json"), original_head).unwrap();
    std::fs::write(
        directory.join("cas-readdress-journal.json"),
        serde_json::to_vec_pretty(&journal).unwrap(),
    )
    .unwrap();
    std::fs::write(&head_path, &head).unwrap();
    let p = provider(&directory, false);
    let result = pollster::block_on(p.open_project(
        ProjectLocator::DesktopPath(project_root),
        ProjectAccessMode::Writable,
    ));
    let error = match result {
        Ok(_) => panic!("hash-valid changed birth was admitted"),
        Err(error) => error,
    };
    let text = format!("{error:?}");
    std::fs::write(directory.join("cold-rejection.txt"), &text).unwrap();
    println!("PROPERTY_BIRTH_CAS_REJECTION {text}");
    assert!(
        !text.contains("hash mismatch")
            && !text.contains("CAS logical length")
            && !text.contains("CAS original byte identity"),
        "negative must pass byte/CAS identity and reach semantic validation"
    );
    assert!(
        text.contains("PropertyTopology") || text.contains("original") || text.contains("endpoint"),
        "must record actual semantic replay/cause/endpoint rejection, got {text}"
    );
}
