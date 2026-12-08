//! 基础属性子集的正式 Provider/Session Native 与真实 IDB 共用验收。
//! 该子集不是 main v4 的能力上限；复杂参数与值由第四版回归覆盖。
//! A backend reopen is not a process/browser cold start. These same two logical
//! cases must execute on Native and Chrome; compilation alone is not acceptance.
#![cfg(feature = "memory-first-authoring")]

use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::*;
use cell_semantics::*;
use cell_storage::OperationContext;
use std::{collections::BTreeMap, sync::Arc};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

const PROFILE: &str = "qa.reference-properties.v1";
const LIMIT: usize = 32 * 1024 * 1024;
const ROOT: &str = "/Volumes/App/codex/cell-r4d-property-20261029";
static CASE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Backend {
    #[cfg(not(target_arch = "wasm32"))]
    directory: std::path::PathBuf,
}
impl Backend {
    fn new(case: &str) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let parent = std::path::Path::new(ROOT).join("session-projects");
            std::fs::create_dir_all(&parent).unwrap();
            let unique: ProjectCommandId = SystemIdGenerator.generate();
            let directory = parent.join(format!("{case}-{unique}"));
            std::fs::create_dir(&directory).unwrap();
            println!("reference loop task-owned Fs root={}", directory.display());
            Self { directory }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = case;
            println!("reference loop real WebProvider/IDB; use isolated QA profile/origin");
            Self {}
        }
    }
    async fn provider(&self) -> ProjectStoreProviderHandle {
        #[cfg(not(target_arch = "wasm32"))]
        let provider: ProjectStoreProviderHandle = Arc::new(
            DesktopProjectStoreProvider::with_user_state_root(self.directory.join("user-state")),
        );
        #[cfg(target_arch = "wasm32")]
        let provider: ProjectStoreProviderHandle =
            std::rc::Rc::new(WebProjectStoreProvider::open().await.unwrap());
        provider
            .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
            .unwrap();
        provider
            .register_creation_template(Arc::new(
                BlueprintCreationTemplate::new(
                    PROFILE,
                    vec![
                        ProjectTemplateAsset {
                            kind: db::AssetKind::Blueprint,
                            path: db::AssetPath::new("Graphs/A.bp").unwrap(),
                            display_name: "Owner A".into(),
                        },
                        ProjectTemplateAsset {
                            kind: db::AssetKind::Blueprint,
                            path: db::AssetPath::new("Graphs/B.bp").unwrap(),
                            display_name: "Owner B".into(),
                        },
                    ],
                )
                .unwrap(),
            ))
            .unwrap();
        provider
    }
    fn request(&self, name: &str) -> ProjectCreateRequest {
        ProjectCreateRequest {
            name: name.into(),
            #[cfg(not(target_arch = "wasm32"))]
            locator: Some(ProjectLocator::DesktopPath(
                self.directory.join("created.cell"),
            )),
            #[cfg(target_arch = "wasm32")]
            locator: None,
        }
    }
    fn locator(&self, project: db::ProjectId) -> ProjectLocator {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = project;
            ProjectLocator::DesktopPath(self.directory.join("created.cell"))
        }
        #[cfg(target_arch = "wasm32")]
        {
            ProjectLocator::BrowserProject(project)
        }
    }
}

async fn create(
    backend: &Backend,
    provider: &ProjectStoreProviderHandle,
    pair: bool,
) -> ProjectSessionHandle {
    let request = backend.request(if pair {
        "Reference pair"
    } else {
        "Reference empty"
    });
    let request = if pair {
        ProjectLifecycleRequest::create_with_profile(request, PROFILE.into())
    } else {
        ProjectLifecycleRequest::create(request)
    };
    let cid = request.command_id;
    let result = ProjectLifecycleCommands::trusted_local(provider.as_ref())
        .execute(request)
        .await;
    assert_eq!(result.command_id, cid);
    match result.outcome {
        ProjectLifecycleOutcome::Created(session) => {
            assert_eq!(session.manifest().format, db::PROJECT_FORMAT);
            assert_eq!(
                session.manifest().format_version,
                db::PROJECT_FORMAT_VERSION
            );
            session
        }
        _ => panic!("formal create did not return Created; no legacy/toy fallback"),
    }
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
async fn saved(session: &ProjectSessionHandle, asset: db::AssetId) -> Vec<u8> {
    let revision = session.current_catalog().unwrap().assets[&asset]
        .current_revision
        .expect("formally created owner has a saved baseline");
    session
        .read_saved_author_document(
            ProjectSavedAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                revision,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: LIMIT as u64,
            },
            OperationContext::default(),
        )
        .await
        .unwrap()
        .bytes
}
fn bytes(document: &ProjectAuthorDocument) -> Vec<u8> {
    document.document.bytes.materialize(LIMIT).unwrap().to_vec()
}

async fn history(session: &ProjectSessionHandle, undo: bool) -> ProjectSessionEditResult {
    let cid = SystemIdGenerator.generate();
    let result = session
        .accept_session_edit(
            cid,
            if undo {
                ProjectCommand::Undo
            } else {
                ProjectCommand::Redo
            },
            "real public history".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(result.command_id, cid);
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    result
}

async fn preserve_scope(session: &ProjectSessionHandle, scope: ProjectSessionSaveScope) {
    let cid = SystemIdGenerator.generate();
    let cursor = session.edit_cursor().unwrap();
    let revision = session.current_project_revision().unwrap();
    let plan = session
        .prepare_session_save_scoped_with_history(
            cid,
            scope.clone(),
            ProjectSessionSaveHistory::Preserve,
            "real owner Preserve".into(),
            revision,
            cursor,
        )
        .await
        .unwrap();
    assert_eq!(plan.scope(), scope);
    assert_eq!(plan.history_policy(), ProjectSessionSaveHistory::Preserve);
    assert_eq!(plan.expected_edit(), cursor);
    assert_eq!(plan.expected_published_revision(), revision);
    let result = session.apply_prepared_session_save(plan).await.unwrap();
    assert_eq!(result.command.command_id, cid);
    assert_eq!(result.command.status, ProjectCommandStatus::Applied);
}

async fn preserve_owner(session: &ProjectSessionHandle, asset: db::AssetId) {
    preserve_scope(session, ProjectSessionSaveScope::Document(asset)).await;
}
async fn edit(s: &ProjectSessionHandle, command: ProjectCommand) -> ProjectSessionEditResult {
    let cid = SystemIdGenerator.generate();
    let cursor = s.edit_cursor().unwrap();
    let history = s.history_state().unwrap();
    let revision = s.current_project_revision().unwrap();
    let plan = s
        .prepare_session_edit(
            cid,
            command,
            "R4D reviewed property QA".into(),
            revision,
            cursor,
        )
        .await
        .unwrap();
    assert_eq!(plan.preview().command_id, cid);
    assert_eq!(s.edit_cursor().unwrap(), cursor, "preview must not author");
    assert_eq!(s.history_state().unwrap(), history);
    assert_eq!(s.current_project_revision().unwrap(), revision);
    let result = s.apply_prepared_session_edit(plan).await.unwrap();
    assert_eq!(result.command_id, cid);
    assert_eq!(result.status, ProjectSessionEditStatus::AcceptedInSession);
    result
}
async fn property(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    title: &str,
) -> ProjectSessionEditResult {
    let source = author(s, asset).await;
    let doc = decode_program(&bytes(&source)).unwrap();
    let d = doc.attachment.inline_definition().unwrap();
    let target = node_semantic_ref(
        asset.into_raw(),
        GraphTarget::Definition {
            definition: d.id,
            graph: doc.main_graph,
        },
        d.graph(doc.main_graph).unwrap().nodes[0].id,
    );
    edit(
        s,
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target,
                operation: "blueprint.property_set".parse().unwrap(),
                arguments: BTreeMap::from([
                    (
                        "blueprint.property_name".parse().unwrap(),
                        SemanticValue::Text("blueprint.title".into()),
                    ),
                    (
                        "blueprint.property_value".parse().unwrap(),
                        SemanticValue::Text(title.into()),
                    ),
                ]),
                expected_revision: Some(source.document.revision),
                dry_run: false,
            },
        },
    )
    .await
}
async fn semantic(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    target: SemanticRef,
    operation: &str,
    arguments: BTreeMap<SemanticName, SemanticValue>,
    revision: u64,
) -> ProjectSessionEditResult {
    edit(
        s,
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target,
                operation: operation.parse().unwrap(),
                arguments,
                expected_revision: Some(revision),
                dry_run: false,
            },
        },
    )
    .await
}
async fn check_field(
    s: &ProjectSessionHandle,
    asset: db::AssetId,
    id: NodeId,
    field: &str,
    value: SemanticValue,
) {
    let before = author(s, asset).await;
    let mut expected = decode_program(&bytes(&before)).unwrap();
    let graph = expected.main_graph;
    let definition = expected.attachment.inline_definition().unwrap().id;
    let node = expected
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .nodes
        .iter_mut()
        .find(|n| n.id == id)
        .unwrap();
    match (field, &value) {
        ("blueprint.enabled", SemanticValue::Bool(v)) => node.enabled = *v,
        ("blueprint.value", SemanticValue::Number(v)) => node.property = NodeProperty::Float(*v),
        ("blueprint.value", SemanticValue::Integer(v)) => node.property = NodeProperty::Integer(*v),
        ("blueprint.value", SemanticValue::Bool(v)) => node.property = NodeProperty::Boolean(*v),
        ("blueprint.value", SemanticValue::Text(v)) => {
            node.property = NodeProperty::Text(v.clone())
        }
        _ => unreachable!(),
    }
    let expected_bytes = encode_program(&expected).unwrap();
    assert_ne!(
        bytes(&before),
        expected_bytes,
        "backend matrix must really change {field}"
    );
    let target = node_semantic_ref(
        asset.into_raw(),
        GraphTarget::Definition { definition, graph },
        id,
    );
    let arguments = BTreeMap::from([
        (
            "blueprint.property_name".parse().unwrap(),
            SemanticValue::Text(field.into()),
        ),
        ("blueprint.property_value".parse().unwrap(), value),
    ]);
    let changed = semantic(
        s,
        asset,
        target.clone(),
        "blueprint.property_set",
        arguments.clone(),
        before.document.revision,
    )
    .await;
    assert_eq!(changed.to.seq, changed.from.seq + 1);
    let after = author(s, asset).await;
    assert_eq!(
        bytes(&after),
        expected_bytes,
        "complete owning body and all Node/Pin identities"
    );
    let history = s.history_state().unwrap();
    let cursor = s.edit_cursor().unwrap();
    let same = semantic(
        s,
        asset,
        target,
        "blueprint.property_set",
        arguments,
        after.document.revision,
    )
    .await;
    assert_eq!(same.from, same.to);
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history);
    let unchanged = author(s, asset).await;
    assert_eq!(unchanged.document.revision, after.document.revision);
    assert_eq!(unchanged.document.dirty, after.document.dirty);
    assert_eq!(bytes(&unchanged), expected_bytes);
}
async fn scalar_backend_matrix(s: &ProjectSessionHandle, asset: db::AssetId) {
    for (template, kind, value) in [
        (
            NodeTemplate::Float,
            "blueprint.data.float",
            SemanticValue::Number(12.5),
        ),
        (
            NodeTemplate::Integer,
            "blueprint.data.integer",
            SemanticValue::Integer(42),
        ),
        (
            NodeTemplate::Boolean,
            "blueprint.data.boolean",
            SemanticValue::Bool(false),
        ),
        (
            NodeTemplate::Text,
            "blueprint.data.text",
            SemanticValue::Text("完整文本".into()),
        ),
    ] {
        let before = author(s, asset).await;
        let doc = decode_program(&bytes(&before)).unwrap();
        let definition = doc.attachment.inline_definition().unwrap().id;
        semantic(
            s,
            asset,
            graph_semantic_ref(
                asset.into_raw(),
                GraphTarget::Definition {
                    definition,
                    graph: doc.main_graph,
                },
            ),
            "blueprint.node_create",
            BTreeMap::from([(
                "blueprint.node_kind".parse().unwrap(),
                SemanticValue::Text(kind.into()),
            )]),
            before.document.revision,
        )
        .await;
        let made = decode_program(&bytes(&author(s, asset).await)).unwrap();
        let node = made
            .attachment
            .inline_definition()
            .unwrap()
            .graph(made.main_graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.template == template)
            .unwrap()
            .id;
        check_field(s, asset, node, "blueprint.value", value).await;
        if template == NodeTemplate::Float {
            check_field(
                s,
                asset,
                node,
                "blueprint.enabled",
                SemanticValue::Bool(false),
            )
            .await;
        }
    }
}
async fn ordinary_property_lifecycle() {
    let backend = Backend::new("properties");
    let provider = backend.provider().await;
    let s = create(&backend, &provider, false).await;
    let project = s.manifest().project_id;
    edit(
        &s,
        ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project { id: project },
            name: "Properties.bp".into(),
            kind: db::AssetKind::Blueprint,
        },
    )
    .await;
    let a = *s.current_catalog().unwrap().assets.keys().next().unwrap();
    preserve_scope(&s, ProjectSessionSaveScope::Project).await;
    scalar_backend_matrix(&s, a).await;
    preserve_scope(&s, ProjectSessionSaveScope::Project).await;
    let baseline = saved(&s, a).await;
    let original = decode_program(&baseline).unwrap();
    // Preview rejection must preserve all earlier confirmed content and history.
    for (field, value) in [
        ("blueprint.library_input", SemanticValue::Number(3.)),
        ("blueprint.title", SemanticValue::Bool(false)),
        ("blueprint.value", SemanticValue::List(vec![])),
    ] {
        let before = author(&s, a).await;
        let cursor = s.edit_cursor().unwrap();
        let history = s.history_state().unwrap();
        let d = original.attachment.inline_definition().unwrap();
        let bad = SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: node_semantic_ref(
                a.into_raw(),
                GraphTarget::Definition {
                    definition: d.id,
                    graph: original.main_graph,
                },
                d.graph(original.main_graph).unwrap().nodes[0].id,
            ),
            operation: "blueprint.property_set".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    "blueprint.property_name".parse().unwrap(),
                    SemanticValue::Text(field.into()),
                ),
                ("blueprint.property_value".parse().unwrap(), value),
            ]),
            expected_revision: Some(before.document.revision),
            dry_run: false,
        };
        assert!(
            s.prepare_session_edit(
                SystemIdGenerator.generate(),
                ProjectCommand::ApplySemanticAction {
                    asset: a,
                    request: bad
                },
                "invalid preview".into(),
                s.current_project_revision().unwrap(),
                cursor
            )
            .await
            .is_err()
        );
        assert_eq!(s.edit_cursor().unwrap(), cursor);
        assert_eq!(s.history_state().unwrap(), history);
        assert_eq!(bytes(&author(&s, a).await), bytes(&before));
    }
    let first = property(&s, a, "first confirmed").await;
    let changed = bytes(&author(&s, a).await);
    assert_ne!(changed, baseline);
    assert_eq!(
        saved(&s, a).await,
        baseline,
        "SelectedSaved remains original before Save"
    );
    let cursor = s.edit_cursor().unwrap();
    let history_before = s.history_state().unwrap();
    let author_before = author(&s, a).await;
    let same = property(&s, a, "first confirmed").await;
    assert_eq!(same.from, same.to);
    assert_eq!(s.edit_cursor().unwrap(), cursor);
    assert_eq!(s.history_state().unwrap(), history_before);
    let same_doc = author(&s, a).await;
    assert_eq!(same_doc.document.revision, author_before.document.revision);
    assert_eq!(same_doc.document.dirty, author_before.document.dirty);
    assert_eq!(bytes(&same_doc), changed);
    history(&s, true).await;
    assert_eq!(bytes(&author(&s, a).await), baseline);
    history(&s, false).await;
    assert_eq!(bytes(&author(&s, a).await), changed);
    let checkpoint = s
        .prepare_session_save_scoped_with_history(
            SystemIdGenerator.generate(),
            ProjectSessionSaveScope::Document(a),
            ProjectSessionSaveHistory::Checkpoint,
            "property checkpoint".into(),
            s.current_project_revision().unwrap(),
            s.edit_cursor().unwrap(),
        )
        .await
        .unwrap();
    let checkpoint = s.apply_prepared_session_save(checkpoint).await.unwrap();
    assert_eq!(checkpoint.command.status, ProjectCommandStatus::Applied);
    assert_eq!(saved(&s, a).await, changed);
    history(&s, true).await; // UndoSave retains current author body.
    assert_eq!(bytes(&author(&s, a).await), changed);
    assert!(author(&s, a).await.document.dirty);
    history(&s, false).await;
    assert_eq!(bytes(&author(&s, a).await), changed);
    property(&s, a, "checkpoint tail").await;
    let tail = bytes(&author(&s, a).await);
    let cursor = s.edit_cursor().unwrap();
    assert_eq!(s.flush_session_recovery().await.unwrap(), cursor.seq);
    drop(s);
    drop(provider);
    let provider = backend.provider().await;
    let s = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(bytes(&author(&s, a).await), tail);
    assert_eq!(saved(&s, a).await, changed);
    history(&s, true).await;
    assert_eq!(bytes(&author(&s, a).await), changed);
    history(&s, false).await;
    assert_eq!(bytes(&author(&s, a).await), tail);
    property(&s, a, "cold reopen continued edit").await;
    preserve_owner(&s, a).await;
    let final_bytes = bytes(&author(&s, a).await);
    let final_doc = decode_program(&final_bytes).unwrap();
    assert_eq!(original.main_graph, final_doc.main_graph);
    assert_eq!(
        original.attachment.inline_definition().unwrap().graphs[0]
            .data
            .nodes[0]
            .id,
        final_doc.attachment.inline_definition().unwrap().graphs[0]
            .data
            .nodes[0]
            .id
    );
    assert_eq!(first.to.seq, first.from.seq + 1);
    drop(s);
    drop(provider);
    let provider = backend.provider().await;
    let s = provider
        .open_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(bytes(&author(&s, a).await), final_bytes);
    assert_eq!(saved(&s, a).await, final_bytes);
    drop(s);
    drop(provider);
    let provider = backend.provider().await;
    let readonly = provider
        .open_project(backend.locator(project), ProjectAccessMode::ReadOnly)
        .await
        .unwrap();
    let doc = author(&readonly, a).await;
    let d = final_doc.attachment.inline_definition().unwrap();
    let node = &d.graph(final_doc.main_graph).unwrap().nodes[0];
    let same = SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target: node_semantic_ref(
            a.into_raw(),
            GraphTarget::Definition {
                definition: d.id,
                graph: final_doc.main_graph,
            },
            node.id,
        ),
        operation: "blueprint.property_set".parse().unwrap(),
        arguments: BTreeMap::from([
            (
                "blueprint.property_name".parse().unwrap(),
                SemanticValue::Text("blueprint.title".into()),
            ),
            (
                "blueprint.property_value".parse().unwrap(),
                SemanticValue::Text(node.title.clone()),
            ),
        ]),
        expected_revision: Some(doc.document.revision),
        dry_run: false,
    };
    assert!(
        readonly
            .prepare_session_edit(
                SystemIdGenerator.generate(),
                ProjectCommand::ApplySemanticAction {
                    asset: a,
                    request: same
                },
                "readonly no-op forbidden".into(),
                readonly.current_project_revision().unwrap(),
                readonly.edit_cursor().unwrap()
            )
            .await
            .is_err()
    );
    assert_eq!(bytes(&author(&readonly, a).await), final_bytes);
}
async fn create_paged_blueprint(
    backend: &Backend,
    provider: &ProjectStoreProviderHandle,
    name: &str,
) -> (ProjectDocumentProjectHandle, db::AssetId) {
    let s = ProjectLifecycleCommands::trusted_local(provider.as_ref())
        .create_empty_document_project(backend.request(name))
        .await
        .unwrap();
    let created = s
        .execute_project_command(
            s.current_revision().unwrap(),
            SystemIdGenerator.generate(),
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project {
                    id: s.manifest().project_id,
                },
                name: format!("{name}.blueprint"),
                kind: db::AssetKind::Blueprint,
            },
        )
        .await
        .unwrap();
    let asset = created
        .diff
        .changes
        .iter()
        .find_map(|change| match change {
            ProjectChange::EntryCreated { entry } => match entry.key {
                ProjectEntryRef::Asset { id } => Some(id),
                _ => None,
            },
            _ => None,
        })
        .unwrap();
    s.flush_document_recovery().await.unwrap();
    (s, asset)
}

async fn node_size_lifecycle() {
    let backend = Backend::new("node-size");
    let provider = backend.provider().await;
    let (s, asset) = create_paged_blueprint(&backend, &provider, "Blueprint size").await;
    let project = s.manifest().project_id;
    let initial = s.open_document(asset).await.unwrap();
    let starting_bytes = initial.working.encode();
    let program = decode_program(&starting_bytes).unwrap();
    let definition = program.attachment.inline_definition().unwrap();
    let graph_id = program.main_graph;
    let graph = definition.graph(graph_id).unwrap();
    let node = &graph.nodes[0];
    let initial_layout = graph.node_presentation(node);
    let node_id = node.id;
    let target = node_semantic_ref(
        asset.into_raw(),
        GraphTarget::Definition {
            definition: definition.id,
            graph: graph_id,
        },
        node_id,
    );
    let command = |baseline: ProjectDocumentBaseline, field: &str, value: f64| {
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: target.clone(),
                operation: "blueprint.property_set".parse().unwrap(),
                arguments: BTreeMap::from([
                    (
                        "blueprint.property_name".parse().unwrap(),
                        SemanticValue::Text(field.into()),
                    ),
                    (
                        "blueprint.property_value".parse().unwrap(),
                        SemanticValue::Number(value),
                    ),
                ]),
                expected_revision: Some(baseline.document_revision()),
                dry_run: false,
            },
        }
    };
    let expected = |size| {
        let mut program = program.clone();
        let graph = program
            .attachment
            .inline_definition_mut()
            .unwrap()
            .graphs
            .iter_mut()
            .find(|graph| graph.id == graph_id)
            .unwrap();
        graph.data.presentation.nodes.insert(
            node_id,
            NodePresentation {
                position: initial_layout.position,
                size,
            },
        );
        encode_program(&program).unwrap()
    };
    let current = || s.current_open_document(asset).unwrap().working.encode();
    let width = s
        .execute_document_command(
            initial.baseline,
            command(initial.baseline, "blueprint.width", 320.25),
        )
        .await
        .unwrap()
        .baseline;
    let after_width = expected([320.25, initial_layout.size[1]]);
    assert_eq!(current(), after_width);
    s.flush_document_recovery().await.unwrap();
    let height = s
        .execute_document_command(width, command(width, "blueprint.height", 140.5))
        .await
        .unwrap()
        .baseline;
    let after_size = expected([320.25, 140.5]);
    assert_eq!(current(), after_size);
    s.flush_document_recovery().await.unwrap();
    let no_change = s
        .execute_document_command(height, command(height, "blueprint.height", 140.5))
        .await
        .unwrap();
    assert_eq!(no_change.result.status, ProjectCommandStatus::Validated);
    assert_eq!(no_change.baseline, height);
    assert_eq!(s.document_history(height).unwrap().undo_len, 2);
    let mut baseline = height;
    for (command, expected) in [
        (ProjectCommand::Undo, &after_width),
        (ProjectCommand::Undo, &starting_bytes),
        (ProjectCommand::Redo, &after_width),
        (ProjectCommand::Redo, &after_size),
    ] {
        baseline = s
            .execute_document_command(baseline, command)
            .await
            .unwrap()
            .baseline;
        assert_eq!(&current(), expected);
        s.flush_document_recovery().await.unwrap();
    }
    let saved = s
        .save_document_project(baseline, SystemIdGenerator.generate())
        .await
        .unwrap();
    assert_eq!(saved.result.status, ProjectCommandStatus::Applied);
    assert_eq!(
        s.open_saved_document(asset).await.unwrap().working.encode(),
        after_size
    );
    drop(s);
    drop(provider);
    let provider = backend.provider().await;
    let reopened = provider
        .open_document_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    let restored = reopened.open_document(asset).await.unwrap();
    assert_eq!(restored.working.encode(), after_size);
    assert_eq!(
        reopened
            .document_history(restored.baseline)
            .unwrap()
            .undo_len,
        0
    );
}

async fn event_entry_deletion_lifecycle() {
    let backend = Backend::new("event-entry-delete");
    let provider = backend.provider().await;
    let (session, asset) = create_paged_blueprint(&backend, &provider, "Event entry").await;
    let project = session.manifest().project_id;
    let initial = session.open_document(asset).await.unwrap();
    let starting_bytes = initial.working.encode();
    let initial_saved = session
        .save_document_project(initial.baseline, SystemIdGenerator.generate())
        .await
        .unwrap();
    assert_eq!(initial_saved.result.status, ProjectCommandStatus::Applied);
    let baseline = initial_saved.baseline;
    assert_eq!(
        session
            .open_saved_document(asset)
            .await
            .unwrap()
            .working
            .encode(),
        starting_bytes
    );
    let mut expected = decode_program(&starting_bytes).unwrap();
    let graph = expected.main_graph;
    let definition = expected.attachment.inline_definition_mut().unwrap();
    let [event] = definition.events.as_mut_slice() else {
        panic!("default Program must have one event");
    };
    let entry = event.entry.take().expect("default event entry");
    assert_eq!(definition.handlers.len(), 1);
    assert_eq!(definition.handlers[0].entry, entry);
    definition.handlers.clear();
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    assert_eq!(data.nodes.len(), 1);
    assert_eq!(data.nodes.pop().unwrap().id, entry);
    data.presentation.nodes.remove(&entry);
    let target = node_semantic_ref(
        asset.into_raw(),
        GraphTarget::Definition {
            definition: definition.id,
            graph,
        },
        entry,
    );
    let deleted_bytes = encode_program(&expected).unwrap();
    let deleted = session
        .execute_document_command(
            baseline,
            ProjectCommand::ApplySemanticAction {
                asset,
                request: SemanticActionRequest {
                    request_id: SystemIdGenerator.generate(),
                    target,
                    operation: "blueprint.node_delete".parse().unwrap(),
                    arguments: BTreeMap::new(),
                    expected_revision: Some(baseline.document_revision()),
                    dry_run: false,
                },
            },
        )
        .await
        .unwrap();
    assert_eq!(
        deleted.result.status,
        ProjectCommandStatus::AcceptedInSession
    );
    assert_eq!(
        session.document_history(deleted.baseline).unwrap().undo_len,
        1
    );
    let current = || {
        session
            .current_open_document(asset)
            .unwrap()
            .working
            .encode()
    };
    assert_eq!(current(), deleted_bytes);
    session.flush_document_recovery().await.unwrap();
    let restored = session
        .execute_document_command(deleted.baseline, ProjectCommand::Undo)
        .await
        .unwrap();
    assert_eq!(current(), starting_bytes);
    session.flush_document_recovery().await.unwrap();
    session
        .execute_document_command(restored.baseline, ProjectCommand::Redo)
        .await
        .unwrap();
    assert_eq!(current(), deleted_bytes);
    session.flush_document_recovery().await.unwrap();

    drop(session);
    drop(provider);
    let provider = backend.provider().await;
    let reopened = provider
        .open_document_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    let recovered = reopened.open_document(asset).await.unwrap();
    assert_eq!(recovered.working.encode(), deleted_bytes);
    assert_eq!(
        reopened
            .open_saved_document(asset)
            .await
            .unwrap()
            .working
            .encode(),
        starting_bytes
    );
    let saved = reopened
        .save_document_project(recovered.baseline, SystemIdGenerator.generate())
        .await
        .unwrap();
    assert_eq!(saved.result.status, ProjectCommandStatus::Applied);
    assert_eq!(
        reopened
            .open_saved_document(asset)
            .await
            .unwrap()
            .working
            .encode(),
        deleted_bytes
    );
    drop(reopened);
    drop(provider);

    let provider = backend.provider().await;
    let reopened = provider
        .open_document_project(backend.locator(project), ProjectAccessMode::Writable)
        .await
        .unwrap();
    let author = reopened.open_document(asset).await.unwrap();
    assert_eq!(author.working.encode(), deleted_bytes);
    assert_eq!(
        reopened
            .open_saved_document(asset)
            .await
            .unwrap()
            .working
            .encode(),
        deleted_bytes
    );
    assert_eq!(
        reopened.document_history(author.baseline).unwrap().undo_len,
        0
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn formal_node_size_save_history_reopen() {
    let _serial = CASE_LOCK.lock().unwrap();
    pollster::block_on(node_size_lifecycle());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn formal_node_size_save_history_reopen() {
    node_size_lifecycle().await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn formal_event_entry_delete_history_recovery_and_saved_open() {
    let _serial = CASE_LOCK.lock().unwrap();
    pollster::block_on(event_entry_deletion_lifecycle());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn formal_event_entry_delete_history_recovery_and_saved_open() {
    event_entry_deletion_lifecycle().await;
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn formal_ordinary_properties_save_history_reopen_continue() {
    let _serial = CASE_LOCK.lock().unwrap();
    pollster::block_on(ordinary_property_lifecycle());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test(async)]
async fn formal_ordinary_properties_save_history_reopen_continue() {
    ordinary_property_lifecycle().await;
}

#[path = "reference_project_properties/flow_outputs.rs"]
mod flow_outputs;
