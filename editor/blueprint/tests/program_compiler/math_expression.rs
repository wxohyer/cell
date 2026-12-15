use super::{FakeHost, compile, scope, wire};
use blueprint::*;
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SequenceIdGenerator, SystemIdGenerator};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use cell_storage::OperationContext;
use std::{collections::BTreeMap, path::Path, sync::Arc};

#[path = "../support/format_environment.rs"]
mod format_environment;

const PROFILE: &str = "test.blueprint.math_expression";

struct MathSeed;

impl ProjectCreationTemplate for MathSeed {
    fn profile_id(&self) -> &'static str {
        PROFILE
    }

    fn asset_specs(&self) -> Vec<ProjectTemplateAsset> {
        vec![ProjectTemplateAsset {
            kind: db::AssetKind::Blueprint,
            path: db::AssetPath::new("Graphs/Quadratic.bp").unwrap(),
            display_name: "Quadratic".into(),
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
        let adapter = format_environment::prepared_adapter();
        let mut doc = decode_program(&adapter.create_document(asset)?)?;
        let graph = doc.main_graph;
        let definition = doc.attachment.inline_definition_mut().unwrap();
        let data = &mut definition
            .graphs
            .iter_mut()
            .find(|g| g.id == graph)
            .unwrap()
            .data;
        let entry = data
            .nodes
            .iter()
            .find(|n| n.template == NodeTemplate::BeginPlay)
            .unwrap()
            .id;
        let ids = NamespacedIdGenerator::new(asset.into_raw());
        let print = NodeData::new(ids.derive("print"), NodeTemplate::PrintString);
        let print_id = print.id;
        data.push_node(print, [640., 0.]);
        let mut math = NodeData::new(ids.derive("math"), NodeTemplate::MathExpression);
        // Seed a pre-existing expression without a left-hand side.
        let legacy = blueprint_definition::MathExpression::parse("a + x").unwrap();
        math.property = NodeProperty::Text(legacy.source().into());
        math.dynamic_pins = legacy.pin_definitions();
        math.pins = math
            .dynamic_pins
            .iter()
            .map(|p| ids.derive(format!("math/{}", p.id)))
            .collect();
        let math_id = math.id;
        data.push_node(math, [320., 0.]);
        for (row, name, value) in [(0., "x", 3.), (1., "a", 2.)] {
            let mut constant = NodeData::new(ids.derive(name), NodeTemplate::Float);
            constant.property = NodeProperty::Float(value);
            data.push_node(constant, [0., row * 160. + 160.]);
        }
        wire(definition, graph, entry, "then", print_id, "exec");
        for name in ["x", "a"] {
            wire(definition, graph, ids.derive(name), "value", math_id, name);
        }
        wire(definition, graph, math_id, "result", print_id, "value");
        let bytes = encode_program(&doc)?;
        adapter.validate_document(&bytes)?;
        Ok(bytes)
    }
}

fn provider(root: &Path) -> ProjectStoreProviderHandle {
    let provider: ProjectStoreProviderHandle = Arc::new(
        DesktopProjectStoreProvider::with_user_state_root(root.join("user-state")),
    );
    provider
        .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    provider
        .register_creation_template(Arc::new(MathSeed))
        .unwrap();
    provider
}

async fn author(session: &ProjectSessionHandle, asset: db::AssetId) -> (u64, Vec<u8>) {
    let current = session
        .read_author_document(
            ProjectAuthorDocumentRequest {
                project: session.manifest().project_id,
                asset,
                expected_project_revision: session.current_project_revision().unwrap(),
                max_bytes: 1024 * 1024,
            },
            OperationContext::default(),
        )
        .await
        .unwrap();
    (
        current.document.revision,
        current
            .document
            .bytes
            .materialize(1024 * 1024)
            .unwrap()
            .to_vec(),
    )
}

async fn edit(session: &ProjectSessionHandle, command: ProjectCommand) -> ProjectSessionEditResult {
    session
        .accept_session_edit(
            SystemIdGenerator.generate(),
            command,
            "Quadratic expression".into(),
            session.current_project_revision().unwrap(),
            session.edit_cursor().unwrap(),
        )
        .await
        .unwrap()
}

fn math_node(graph: &GraphData) -> &NodeData {
    graph
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::MathExpression)
        .unwrap()
}

fn evaluate(doc: &BlueprintProgramDocument, owner: SourceOwner, expected: &str) {
    let program = Arc::new(
        compile(
            doc.attachment.inline_definition().unwrap(),
            owner,
            CompileModuleKind::Blueprint {
                main_graph: doc.main_graph,
            },
        )
        .unwrap(),
    );
    let mut ids = SequenceIdGenerator::new(96_200_000);
    let mut invocation = ProgramInvocation::new(
        program.clone(),
        program.startup[0],
        scope(&mut ids),
        NamedValues::new(),
        ExecutionLimits::default(),
    )
    .unwrap();
    let mut host = FakeHost::default();
    assert!(matches!(
        invocation.step(&mut host, 1024).state,
        InvocationState::Completed(_)
    ));
    assert!(
        host.messages.iter().any(|message| message.text == expected),
        "{:?}",
        host.messages
    );
}

#[test]
fn quadratic_expression_project_commands_preserve_wires_and_reopen() {
    pollster::block_on(async {
        let unique: ProjectCommandId = SystemIdGenerator.generate();
        let root = std::env::temp_dir().join(format!("quadratic-{unique}"));
        std::fs::create_dir(&root).unwrap();
        let locator = ProjectLocator::DesktopPath(root.join("quadratic.cell"));
        let store = provider(&root);
        let created = ProjectLifecycleCommands::trusted_local(store.as_ref())
            .execute(ProjectLifecycleRequest::create_with_profile(
                ProjectCreateRequest {
                    name: "Quadratic".into(),
                    locator: Some(locator.clone()),
                },
                PROFILE.into(),
            ))
            .await;
        let session = created.into_session().unwrap();
        let asset = *session
            .current_catalog()
            .unwrap()
            .assets
            .keys()
            .next()
            .unwrap();
        let (baseline_revision, baseline_bytes) = author(&session, asset).await;
        let baseline = decode_program(&baseline_bytes).unwrap();
        let definition = baseline.attachment.inline_definition().unwrap();
        let target = GraphTarget::Definition {
            definition: definition.id,
            graph: baseline.main_graph,
        };
        let baseline_graph = definition.graph(baseline.main_graph).unwrap();
        let original = math_node(baseline_graph);
        let owner = SourceOwner {
            project: session.manifest().project_id.into_raw(),
            resource: asset.into_raw(),
            definition: definition.id,
        };
        let command = |source: &str, revision| ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target: node_semantic_ref(asset.into_raw(), target, original.id),
                operation: "blueprint.property_set".parse().unwrap(),
                arguments: BTreeMap::from([
                    (
                        "blueprint.property_name".parse().unwrap(),
                        SemanticValue::Text("blueprint.math_expression".into()),
                    ),
                    (
                        "blueprint.property_value".parse().unwrap(),
                        SemanticValue::Text(source.into()),
                    ),
                ]),
                expected_revision: Some(revision),
                dry_run: false,
            },
        };
        evaluate(&baseline, owner, "5");
        let before_failure = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        // Inspector prepares a semantic edit locally. Discarding it must leave
        // the current author document and history intact.
        let editor = BlueprintEditor::from_graph_data(baseline_graph).unwrap();
        let draft = inspector_schema::parse_field(
            editor.node(original.id).unwrap(),
            inspector_schema::Field::MathExpression,
            "y=a^2",
        )
        .unwrap();
        let draft_expression = blueprint_definition::MathExpression::parse("y=a^2").unwrap();
        assert_eq!(
            math_expression_disconnected_wires(&editor, original.id, &draft_expression),
            1
        );
        drop(draft);
        assert_eq!(session.edit_cursor().unwrap(), before_failure);
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(author(&session, asset).await.1, baseline_bytes);

        let bad = edit(&session, command("y=a(x-h)^", baseline_revision)).await;
        assert_eq!(bad.status, ProjectSessionEditStatus::Rejected, "{bad:?}");
        assert_eq!(session.edit_cursor().unwrap(), before_failure);
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(
            author(&session, asset).await,
            (baseline_revision, baseline_bytes.clone())
        );

        let mut previous = baseline_bytes;
        let mut revision = baseline_revision;
        for (source, pin_keys, expected_label) in [
            ("y=ax^2+bx+c", ["x", "a", "b", "c", "result"], "y"),
            ("y=a(x-h)^2+k", ["x", "a", "h", "k", "result"], "y"),
            ("y=a(x-x_1)(x-x_2)", ["x", "a", "x_1", "x_2", "result"], "y"),
            ("z=a(x-x_1)(x-x_2)", ["x", "a", "x_1", "x_2", "result"], "z"),
        ] {
            let accepted = edit(&session, command(source, revision)).await;
            assert_eq!(
                accepted.status,
                ProjectSessionEditStatus::AcceptedInSession,
                "{accepted:?}"
            );
            assert_eq!(accepted.to.seq, accepted.from.seq + 1);
            let (current_revision, bytes) = author(&session, asset).await;
            assert_eq!(current_revision, revision + 1);
            let doc = decode_program(&bytes).unwrap();
            let graph = doc
                .attachment
                .inline_definition()
                .unwrap()
                .graph(doc.main_graph)
                .unwrap();
            let node = math_node(graph);
            assert_eq!(node.property, NodeProperty::Text(source.into()));
            assert_eq!(
                node.dynamic_pins
                    .iter()
                    .map(|p| p.id.as_ref())
                    .collect::<Vec<_>>(),
                pin_keys
            );
            assert_eq!(node.dynamic_pins.last().unwrap().label, expected_label);
            for name in ["x", "a", "result"] {
                let pin_id = |n: &NodeData| {
                    n.pins[n.dynamic_pins.iter().position(|p| p.id == name).unwrap()]
                };
                assert_eq!(pin_id(node), pin_id(original), "{name}: {source}");
            }
            assert_eq!(graph.connections, baseline_graph.connections);
            evaluate(&doc, owner, "18");

            assert_eq!(
                edit(&session, ProjectCommand::Undo).await.status,
                ProjectSessionEditStatus::AcceptedInSession
            );
            assert_eq!(author(&session, asset).await.1, previous);
            assert_eq!(
                edit(&session, ProjectCommand::Redo).await.status,
                ProjectSessionEditStatus::AcceptedInSession
            );
            (revision, previous) = author(&session, asset).await;
            assert_eq!(previous, bytes);
        }
        let plan = session
            .prepare_session_save_scoped_with_history(
                SystemIdGenerator.generate(),
                ProjectSessionSaveScope::Project,
                ProjectSessionSaveHistory::Preserve,
                "Save quadratic".into(),
                session.current_project_revision().unwrap(),
                session.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            session
                .apply_prepared_session_save(plan)
                .await
                .unwrap()
                .command
                .status,
            ProjectCommandStatus::Applied
        );
        session.flush_session_recovery().await.unwrap();
        drop(session);
        drop(store);
        let reopened = provider(&root)
            .open_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert_eq!(author(&reopened, asset).await, (revision, previous.clone()));
        let saved = reopened
            .read_saved_author_document(
                ProjectSavedAuthorDocumentRequest {
                    project: reopened.manifest().project_id,
                    asset,
                    revision: reopened.current_catalog().unwrap().assets[&asset]
                        .current_revision
                        .unwrap(),
                    expected_project_revision: reopened.current_project_revision().unwrap(),
                    max_bytes: 1024 * 1024,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        assert_eq!(saved.bytes, previous);
        evaluate(&decode_program(&saved.bytes).unwrap(), owner, "18");
    });
}
