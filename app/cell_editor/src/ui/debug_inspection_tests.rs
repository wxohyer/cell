//! P4: new current-format projects, formal author/import/save, and actual App runs.
//! Production registration belongs to ui/debug_inspection.rs. No synthetic VM/program.
use super::super::blueprint_tests::{create_asset, open, settle};
use super::super::debugger::DebugAccess;
use super::super::*;
use crate::command::ProjectSelection;
use crate::debug_breakpoints::{BreakpointRecord, BreakpointTarget};
use crate::project_controller::ProjectAssetTemplate;
use ::blueprint::{
    DebugCapturePolicy, DebugCommand, DebugPhase, DebugPinState, DebugSnapshotLimits,
    RuntimeMessageChannel, SourceLocation,
};
use blueprint_editor::{
    AuthorValue, BlueprintDefinition, BlueprintPinId as PinId, CompareMode, ConnectionData,
    ExportId, FunctionPurity, GraphDefinition, GraphId, InterfaceDeclaration, InterfaceKind,
    InterfaceVisibility, LocalVariableDeclaration, NodeData, NodeId, NodePresentation,
    NodeProperty, NodeTemplate, PinType, PortDeclaration, VariableDeclaration,
};
use blueprint_editor_frontend::debugger::{
    DebugInspectionModel, DebugSourceTarget, DebuggerIntent,
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectSessionHandle};
use cell_runtime::{
    DebugFrameLease, DebugHistoryLimits, DebugTargetState, DebugTaskLease, RunState,
};
use cell_storage::OperationContext;
use eui_winit::{EuiApplication, PlatformKind};
use std::time::{Duration, Instant};

const PRIVATE_STRING: &str = "P4_PRIVATE_STRING_MUST_NOT_LEAK";
const PRIVATE_TEXT: &str = "P4_PRIVATE_TEXT_MUST_NOT_LEAK";

#[derive(Clone, Copy, Debug)]
enum FixtureKind {
    Success,
    DivideByZero,
}

impl FixtureKind {
    fn label(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::DivideByZero => "fault",
        }
    }
}

#[derive(Debug)]
struct FixtureIds {
    project: db::ProjectId,
    asset: db::AssetId,
    definition: blueprint_editor::DefinitionId,
    main: GraphId,
    outer: GraphId,
    inner: GraphId,
    divide: NodeId,
    add: NodeId,
    branch: NodeId,
    print: NodeId,
    result_pin: PinId,
}

struct Fixture {
    directory: tempfile::TempDir,
    app: CellEditor,
    ids: FixtureIds,
}

fn author(session: &ProjectSessionHandle, asset: db::AssetId) -> ProjectAuthorDocument {
    let snapshot = session.current_explorer_snapshot().unwrap();
    pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: snapshot.project_id,
            asset,
            expected_project_revision: cell_project::ProjectRevision::new(snapshot.generation),
            max_bytes: 32 * 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap()
}

fn graph(definition: &mut BlueprintDefinition, name: &str) -> GraphId {
    let id = SystemIdGenerator.generate();
    definition.graphs.push(GraphDefinition {
        id,
        name: name.into(),
        locals: vec![],
        data: Default::default(),
    });
    id
}

fn node(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    template: NodeTemplate,
    property: NodeProperty,
    title: &str,
    position: [f32; 2],
) -> NodeId {
    // Build one node in a candidate, then accept it only after the formal
    // configurer has validated the entire definition. Never retain unresolved
    // placeholders for the next node's configure_node call to trip over.
    let mut candidate = definition.clone();
    let id = SystemIdGenerator.generate();
    let mut node = NodeData::new(id, template);
    node.title = title.into();
    node.property = property.clone();
    node.validate().unwrap_or_else(|error| {
        panic!("invalid fixture node {title} node={id} graph={graph}: {error:?}")
    });
    let appearance = NodePresentation::for_node(&node, position);
    let data = &mut candidate
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    data.presentation.nodes.insert(id, appearance);
    data.nodes.push(node);
    if template.has_dynamic_signature() {
        blueprint_editor::author_signature::configure_node(
            &mut candidate,
            graph,
            id,
            property,
            &::blueprint::builtin_operation_specs(),
        )
        .unwrap_or_else(|error| {
            let invalid_nodes: Vec<_> = candidate.graphs.iter().flat_map(|owner| {
                owner.data.nodes.iter().filter_map(move |node| {
                    node.validate().err().map(|error| (owner.id, node.id, node.title.as_str(), error))
                })
            }).collect();
            panic!("configure {title} node={id} graph={graph} definition={} invalid_nodes={invalid_nodes:?}: {error:?}", candidate.id)
        });
    } else {
        candidate
            .validate(Default::default())
            .unwrap_or_else(|error| {
                panic!(
                    "accept fixture node {title} node={id} graph={graph} definition={}: {error:?}",
                    candidate.id
                )
            });
    }
    *definition = candidate;
    id
}

fn pin(definition: &BlueprintDefinition, graph: GraphId, node: NodeId, name: &str) -> PinId {
    let node = definition
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.id == node)
        .unwrap();
    (0..node.pin_count())
        .find(|index| node.pin(*index).unwrap().id.as_ref() == name)
        .map(|index| node.pins[index])
        .unwrap_or_else(|| panic!("missing {name} in {} ({:?})", node.title, node.template))
}

fn wire(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    from: NodeId,
    output: &str,
    to: NodeId,
    input: &str,
) {
    let edge = ConnectionData {
        from_node: from,
        from_pin: pin(definition, graph, from, output),
        to_node: to,
        to_pin: pin(definition, graph, to, input),
    };
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data
        .connections
        .push(edge);
}

struct Function {
    graph: GraphId,
    export: ExportId,
    entry: NodeId,
    returned: NodeId,
    numerator: String,
    denominator: String,
    result: String,
}

fn function(definition: &mut BlueprintDefinition, name: &str) -> Function {
    let graph = graph(definition, name);
    let export = SystemIdGenerator.generate();
    let numerator = SystemIdGenerator.generate();
    let denominator = SystemIdGenerator.generate();
    let result = SystemIdGenerator.generate();
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: name.into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![
            PortDeclaration {
                id: numerator,
                name: "numerator".into(),
                data_type: PinType::Number,
            },
            PortDeclaration {
                id: denominator,
                name: "denominator".into(),
                data_type: PinType::Number,
            },
        ],
        outputs: vec![PortDeclaration {
            id: result,
            name: "result".into(),
            data_type: PinType::Number,
        }],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    blueprint_editor::function_layout::initialize_function(definition, export).unwrap();
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    // Replace the initializer's empty-body flow with the actually authored body.
    // Anchors, dynamic signatures and persistent Pin IDs remain initializer-owned.
    let entry = data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::FunctionEntry)
        .unwrap()
        .id;
    let returned = data
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::Return)
        .unwrap()
        .id;
    data.connections.clear();
    Function {
        graph,
        export,
        entry,
        returned,
        numerator: numerator.to_string(),
        denominator: denominator.to_string(),
        result: result.to_string(),
    }
}

fn local(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    name: &str,
) -> blueprint_editor::LocalVariableId {
    let id = SystemIdGenerator.generate();
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .locals
        .push(LocalVariableDeclaration {
            id,
            name: name.into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(0.),
        });
    id
}

fn author_nested_program(
    program: &mut blueprint_editor::BlueprintProgramDocument,
    kind: FixtureKind,
) {
    let main = program.main_graph;
    let definition = program.attachment.inline_definition_mut().unwrap();
    definition.variables.extend([
        VariableDeclaration {
            id: SystemIdGenerator.generate(),
            name: "private_message".into(),
            data_type: PinType::String,
            default: AuthorValue::String(PRIVATE_STRING.into()),
        },
        VariableDeclaration {
            id: SystemIdGenerator.generate(),
            name: "private_text".into(),
            data_type: PinType::Text,
            default: AuthorValue::Text(PRIVATE_TEXT.into()),
        },
    ]);
    let inner = function(definition, "P4 Inner");
    let scratch = local(definition, inner.graph, "inner_scratch");
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == inner.graph)
        .unwrap()
        .locals
        .push(LocalVariableDeclaration {
            id: SystemIdGenerator.generate(),
            name: "private_local".into(),
            data_type: PinType::String,
            default: AuthorValue::String(PRIVATE_STRING.into()),
        });
    let initialize = node(
        definition,
        inner.graph,
        NodeTemplate::SetLocal,
        NodeProperty::Local(Some(scratch)),
        "P4 inner initialize",
        [250., 0.],
    );
    let read = node(
        definition,
        inner.graph,
        NodeTemplate::GetLocal,
        NodeProperty::Local(Some(scratch)),
        "P4 inner scratch",
        [0., 240.],
    );
    let two = node(
        definition,
        inner.graph,
        NodeTemplate::Float,
        NodeProperty::Float(2.),
        "P4 inner literal two",
        [0., 380.],
    );
    let add = node(
        definition,
        inner.graph,
        NodeTemplate::Add,
        NodeProperty::None,
        "P4 watched Add",
        [250., 240.],
    );
    let divide = node(
        definition,
        inner.graph,
        NodeTemplate::Divide,
        NodeProperty::None,
        "P4 Divide",
        [550., 240.],
    );
    wire(
        definition,
        inner.graph,
        inner.entry,
        "then",
        initialize,
        "exec",
    );
    wire(
        definition,
        inner.graph,
        inner.entry,
        &inner.numerator,
        initialize,
        "value",
    );
    wire(
        definition,
        inner.graph,
        initialize,
        "then",
        inner.returned,
        "exec",
    );
    wire(definition, inner.graph, read, "out", add, "a");
    wire(definition, inner.graph, two, "value", add, "b");
    wire(definition, inner.graph, add, "result", divide, "a");
    wire(
        definition,
        inner.graph,
        inner.entry,
        &inner.denominator,
        divide,
        "b",
    );
    wire(
        definition,
        inner.graph,
        divide,
        "result",
        inner.returned,
        &inner.result,
    );
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == inner.graph)
        .unwrap()
        .data
        .presentation
        .nodes
        .get_mut(&inner.returned)
        .unwrap()
        .position = [850., 0.];

    let outer = function(definition, "P4 Outer");
    let counter = local(definition, outer.graph, "outer_counter");
    let initialize = node(
        definition,
        outer.graph,
        NodeTemplate::SetLocal,
        NodeProperty::Local(Some(counter)),
        "P4 outer initialize",
        [250., 0.],
    );
    let read = node(
        definition,
        outer.graph,
        NodeTemplate::GetLocal,
        NodeProperty::Local(Some(counter)),
        "P4 loop counter",
        [0., 240.],
    );
    let limit = node(
        definition,
        outer.graph,
        NodeTemplate::Float,
        NodeProperty::Float(42.),
        "P4 loop limit",
        [0., 380.],
    );
    let comparison = node(
        definition,
        outer.graph,
        NodeTemplate::Compare,
        NodeProperty::Comparison(CompareMode::Less),
        "P4 loop comparison",
        [250., 240.],
    );
    let branch = node(
        definition,
        outer.graph,
        NodeTemplate::Branch,
        NodeProperty::for_template(NodeTemplate::Branch),
        "P4 repeated branch",
        [550., 0.],
    );
    let one = node(
        definition,
        outer.graph,
        NodeTemplate::Float,
        NodeProperty::Float(1.),
        "P4 increment one",
        [550., 380.],
    );
    let add = node(
        definition,
        outer.graph,
        NodeTemplate::Add,
        NodeProperty::None,
        "P4 increment",
        [800., 240.],
    );
    let increment = node(
        definition,
        outer.graph,
        NodeTemplate::SetLocal,
        NodeProperty::Local(Some(counter)),
        "P4 loop assignment",
        [800., 0.],
    );
    let call = node(
        definition,
        outer.graph,
        NodeTemplate::CallFunction,
        NodeProperty::Export(Some(inner.export)),
        "P4 Call Inner",
        [1100., 0.],
    );
    let offset = node(
        definition,
        outer.graph,
        NodeTemplate::Float,
        NodeProperty::Float(8.),
        "P4 outer offset",
        [1100., 380.],
    );
    let result = node(
        definition,
        outer.graph,
        NodeTemplate::Add,
        NodeProperty::None,
        "P4 outer result",
        [1400., 240.],
    );
    wire(
        definition,
        outer.graph,
        outer.entry,
        "then",
        initialize,
        "exec",
    );
    wire(
        definition,
        outer.graph,
        outer.entry,
        &outer.numerator,
        initialize,
        "value",
    );
    wire(definition, outer.graph, initialize, "then", branch, "exec");
    wire(definition, outer.graph, read, "out", comparison, "a");
    wire(definition, outer.graph, limit, "value", comparison, "b");
    wire(
        definition,
        outer.graph,
        comparison,
        "result",
        branch,
        "condition",
    );
    wire(definition, outer.graph, branch, "true", increment, "exec");
    wire(definition, outer.graph, read, "out", add, "a");
    wire(definition, outer.graph, one, "value", add, "b");
    wire(definition, outer.graph, add, "result", increment, "value");
    wire(definition, outer.graph, increment, "then", branch, "exec");
    wire(definition, outer.graph, branch, "false", call, "exec");
    wire(definition, outer.graph, read, "out", call, &inner.numerator);
    wire(
        definition,
        outer.graph,
        outer.entry,
        &outer.denominator,
        call,
        &inner.denominator,
    );
    wire(
        definition,
        outer.graph,
        call,
        "then",
        outer.returned,
        "exec",
    );
    wire(definition, outer.graph, call, &inner.result, result, "a");
    wire(definition, outer.graph, offset, "value", result, "b");
    wire(
        definition,
        outer.graph,
        result,
        "result",
        outer.returned,
        &outer.result,
    );
    definition
        .graphs
        .iter_mut()
        .find(|g| g.id == outer.graph)
        .unwrap()
        .data
        .presentation
        .nodes
        .get_mut(&outer.returned)
        .unwrap()
        .position = [1700., 0.];

    let begin = definition
        .graph(main)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    let forty = node(
        definition,
        main,
        NodeTemplate::Float,
        NodeProperty::Float(40.),
        "P4 argument forty",
        [0., 240.],
    );
    let denominator = node(
        definition,
        main,
        NodeTemplate::Float,
        NodeProperty::Float(match kind {
            FixtureKind::Success => 2.,
            FixtureKind::DivideByZero => 0.,
        }),
        "P4 denominator",
        [0., 380.],
    );
    let call = node(
        definition,
        main,
        NodeTemplate::CallFunction,
        NodeProperty::Export(Some(outer.export)),
        "P4 Call Outer",
        [300., 0.],
    );
    let print = node(
        definition,
        main,
        NodeTemplate::PrintString,
        NodeProperty::for_template(NodeTemplate::PrintString),
        "P4 Print result",
        [650., 0.],
    );
    wire(definition, main, begin, "then", call, "exec");
    wire(definition, main, forty, "value", call, &outer.numerator);
    wire(
        definition,
        main,
        denominator,
        "value",
        call,
        &outer.denominator,
    );
    wire(definition, main, call, "then", print, "exec");
    wire(definition, main, call, &outer.result, print, "value");
}

fn ids_from_author(
    project: db::ProjectId,
    asset: db::AssetId,
    program: &blueprint_editor::BlueprintProgramDocument,
) -> FixtureIds {
    let definition = program.attachment.inline_definition().unwrap();
    let outer = definition
        .graphs
        .iter()
        .find(|g| g.name == "P4 Outer")
        .unwrap()
        .id;
    let inner = definition
        .graphs
        .iter()
        .find(|g| g.name == "P4 Inner")
        .unwrap()
        .id;
    let named = |graph, title: &str| {
        definition
            .graph(graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.title == title)
            .unwrap()
            .id
    };
    let divide = named(inner, "P4 Divide");
    FixtureIds {
        project,
        asset,
        definition: definition.id,
        main: program.main_graph,
        outer,
        inner,
        divide,
        add: named(inner, "P4 watched Add"),
        branch: named(outer, "P4 repeated branch"),
        print: named(program.main_graph, "P4 Print result"),
        result_pin: pin(definition, inner, divide, "result"),
    }
}

fn ready_configuration(app: &mut CellEditor) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.project_controller.breakpoint_configuration().is_err() {
        if let Some(outcome) = app.project_controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        assert!(
            Instant::now() < deadline,
            "personal configuration did not load"
        );
        std::thread::yield_now();
    }
}

fn fixture(kind: FixtureKind) -> Fixture {
    let directory = tempfile::Builder::new()
        .prefix(&format!("{}-", kind.label()))
        .tempdir()
        .unwrap();
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_product_user_state_provider_for_test(directory.path().join("user-state"));
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            directory
                .path()
                .join(format!("p4-{}.cell", kind.label()))
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    let seed = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, seed);
    let session = app.project_controller.application_run_source().unwrap().0;
    let seed_document = author(&session, seed);
    let mut program = blueprint_editor::decode_program(&seed_document.document.bytes).unwrap();
    author_nested_program(&mut program, kind);
    let bytes = blueprint_editor::encode_program(&program).unwrap();
    let before = app.project_controller.document_catalog().unwrap();
    let outcome = app.project_controller.handle(
        "project",
        ProjectExplorerAction::ImportFiles {
            destination_key: seed_document.project.to_string(),
            files: vec![eui_components::ProjectExplorerImportFile {
                name: format!("P4-{}.bp", kind.label()),
                bytes,
            }],
        },
    );
    settle(&mut app, Some(outcome));
    let asset = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(id, _, _)| !before.iter().any(|(old, _, _)| old == id))
        .unwrap()
        .0;
    open(&mut app, asset);
    let outcome = app
        .project_controller
        .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: asset.to_string(),
        }]);
    settle(&mut app, Some(outcome));
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    // Resolve identities from the imported authority, never assume import preserves IDs.
    let current = author(&session, asset);
    let program = blueprint_editor::decode_program(&current.document.bytes).unwrap();
    let ids = ids_from_author(current.project, asset, &program);
    ready_configuration(&mut app);
    for (graph, node) in [(ids.inner, ids.divide), (ids.main, ids.print)] {
        let generation = app
            .project_controller
            .breakpoint_configuration()
            .unwrap()
            .generation();
        app.project_controller
            .set_breakpoint(
                generation,
                BreakpointRecord {
                    target: BreakpointTarget {
                        project: ids.project,
                        asset: ids.asset,
                        definition: ids.definition,
                        graph,
                        node,
                    },
                    enabled: true,
                },
            )
            .unwrap();
    }
    Fixture {
        directory,
        app,
        ids,
    }
}

fn start(app: &mut CellEditor) {
    app.start_application_run().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.application_run_ui.preparing.is_some() || app.application_run_ui.tasks.is_pending() {
        EuiApplication::service_host_work(app);
        assert!(
            Instant::now() < deadline,
            "preparation timed out: {}",
            app.application_run_ui.status
        );
        std::thread::yield_now();
    }
    let shared = app.application_run_ui.shared.borrow();
    let live = shared
        .as_ref()
        .expect("formal prepare_run must install the actual run");
    assert_eq!(live.run.observe().active_time, Duration::ZERO);
    assert!(live.run.observe().tasks > 0);
    let prepared = live.run.prepared_input();
    let program = &prepared.programs[&prepared.frozen.root];
    assert!(program.definition_source.is_some());
    assert_eq!(
        program.owner.resource,
        prepared.frozen.root.asset.into_raw()
    );
    drop(shared);
    // Explicit Host control proof for this test's bounded diagnostic policy.
    // App production startup installs its own editor policy independently.
    app.authorize_debug_access(DebugAccess::Control).unwrap();
    let mut shared = app.application_run_ui.shared.borrow_mut();
    let live = shared.as_mut().unwrap();
    live.run
        .session_mut()
        .set_debug_capture_policy(
            DebugCapturePolicy {
                trace_events: 512,
                trace_bytes: 128 * 1024,
                ..DebugCapturePolicy::editor()
            },
            DebugHistoryLimits::default(),
        )
        .unwrap();
}

fn tick_until_pause(app: &mut CellEditor, graph: GraphId, node: NodeId) {
    {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        for attempt in 0..128 {
            live.run.tick(Duration::ZERO, &mut live.host).unwrap();
            let observation = live.run.observe();
            assert_eq!(observation.faulted_instances, 0, "{observation:?}");
            if observation.state == RunState::Paused {
                let lease = live.run.session().debug_selection().unwrap();
                let snapshot = live
                    .run
                    .session()
                    .debug_frames(&lease, DebugSnapshotLimits::default())
                    .unwrap();
                assert_eq!(snapshot.pause.cursor.source.graph, graph);
                assert_eq!(snapshot.pause.cursor.source.node, Some(node));
                assert_eq!(snapshot.pause.cursor.phase, DebugPhase::BeforeNode);
                break;
            }
            assert_ne!(
                observation.state,
                RunState::Completed,
                "configured breakpoint skipped"
            );
            assert!(
                attempt < 127,
                "current-format graph did not reach its breakpoint"
            );
        }
    }
    app.poll_runtime_debugger();
    app.open_runtime_debugger().unwrap();
}

fn paused_frames(app: &CellEditor) -> (DebugTaskLease, ::blueprint::InvocationDebugSnapshot) {
    app.authorize_debug_access(DebugAccess::Inspect).unwrap();
    let shared = app.application_run_ui.shared.borrow();
    let session = shared.as_ref().unwrap().run.session();
    let lease = session.debug_selection().unwrap();
    let snapshot = session
        .debug_frames(&lease, DebugSnapshotLimits::default())
        .unwrap();
    (lease, snapshot)
}

fn inspection_intent(app: &mut CellEditor, intent: DebuggerIntent) -> Result<(), String> {
    app.execute_debug_inspection_intent(intent)
        .expect("P4 inspection intent must be handled by the App")
}

fn runtime_snapshot(app: &CellEditor) -> String {
    let shared = app.application_run_ui.shared.borrow();
    let run = &shared.as_ref().unwrap().run;
    format!(
        "{:?}\n{:?}",
        run.observe(),
        run.session()
            .debug_targets(run.session().limits().tasks)
            .unwrap()
    )
}

fn author_snapshot(app: &CellEditor, asset: db::AssetId) -> String {
    let session = app.project_controller.application_run_source().unwrap().0;
    let current = author(&session, asset);
    let snapshot = app.project_controller.blueprint_snapshot().unwrap();
    let author_state = (
        snapshot.project,
        snapshot.asset,
        snapshot.graph,
        snapshot.project_revision,
        snapshot.document_revision,
        snapshot.dirty,
        snapshot.document.to_graph_data().unwrap(),
    );
    format!(
        "{:?}\n{:?}\n{:?}",
        current,
        author_state,
        app.project_controller.history_state_for_test()
    )
}

fn assert_redacted(model: &DebugInspectionModel) {
    let text = format!("{model:?}");
    assert!(
        !text.contains(PRIVATE_STRING),
        "String private value escaped Host redaction"
    );
    assert!(
        !text.contains(PRIVATE_TEXT),
        "Text private value escaped Host redaction"
    );
}

#[test]
fn p4_current_format_nested_frames_app_inspection_is_read_only_and_redacted() {
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Success);
    start(&mut app);
    tick_until_pause(&mut app, ids.inner, ids.divide);
    let (lease, snapshot) = paused_frames(&app);
    assert!(
        snapshot.frames.len() >= 3,
        "main -> Outer -> Inner must be real VM frames"
    );
    let index = snapshot
        .frames
        .iter()
        .position(|frame| frame.graph == ids.inner)
        .unwrap();
    let frame = &snapshot.frames[index];
    assert!(
        frame.arguments.iter().any(|value| value.name == "numerator"
            && value.value == Some(::blueprint::Value::Float(42.)))
    );
    assert!(
        frame
            .arguments
            .iter()
            .any(|value| value.name == "denominator"
                && value.value == Some(::blueprint::Value::Float(2.)))
    );
    assert!(
        frame
            .locals
            .iter()
            .any(|value| value.name == "inner_scratch"
                && value.value == Some(::blueprint::Value::Float(42.)))
    );
    let runtime_before = runtime_snapshot(&app);
    let author_before = author_snapshot(&app, ids.asset);
    let model = app.debug_inspection_model();
    assert!(model.can_inspect);
    assert!(model.frames.len() >= 3);
    inspection_intent(&mut app, DebuggerIntent::SelectFrame(index)).unwrap();
    let selected = app.debug_inspection_model();
    assert_eq!(selected.selected_frame, Some(index));
    assert!(
        selected
            .frame_values
            .iter()
            .any(|value| value.group == "parameters"
                && value.name == "numerator"
                && value.value.contains("42"))
    );
    assert!(
        selected
            .frame_values
            .iter()
            .any(|value| value.group == "locals"
                && value.name == "inner_scratch"
                && value.value.contains("42"))
    );
    assert!(
        selected
            .frame_values
            .iter()
            .any(|value| value.name == "private_local")
    );
    assert!(
        selected
            .instance_values
            .iter()
            .any(|value| value.name == "private_message")
    );
    assert!(
        selected
            .instance_values
            .iter()
            .any(|value| value.name == "private_text")
    );
    let outer_index = snapshot
        .frames
        .iter()
        .position(|frame| frame.graph == ids.outer)
        .unwrap();
    inspection_intent(&mut app, DebuggerIntent::SelectFrame(outer_index)).unwrap();
    let outer = app.debug_inspection_model();
    for (name, expected) in [("numerator", "42"), ("denominator", "2")] {
        assert!(
            outer.frame_values.iter().any(|value| {
                value.group == "temporaries" && value.name == name && value.value == expected
            }),
            "call temporaries must use frozen author port names: {outer:?}"
        );
    }
    assert!(
        outer
            .frame_values
            .iter()
            .all(|value| !value.name.starts_with("bpport:"))
    );
    inspection_intent(&mut app, DebuggerIntent::SelectFrame(index)).unwrap();
    assert_redacted(&selected);
    assert!(selected.can_watch);
    assert!(!selected.pin_choices.is_empty());
    inspection_intent(&mut app, DebuggerIntent::SelectWatchPin(0)).unwrap();
    inspection_intent(&mut app, DebuggerIntent::AddWatch).unwrap();
    let watched = app.debug_inspection_model();
    assert_eq!(watched.watches.len(), 1);
    inspection_intent(&mut app, DebuggerIntent::SelectWatch(0)).unwrap();
    let watched = app.debug_inspection_model();
    assert!(!watched.watch_detail.is_empty());
    assert_redacted(&watched);
    inspection_intent(&mut app, DebuggerIntent::RemoveWatch).unwrap();
    assert!(app.debug_inspection_model().watches.is_empty());
    if !selected.trace.is_empty() {
        inspection_intent(&mut app, DebuggerIntent::SelectTrace(0)).unwrap();
        assert!(!app.debug_inspection_model().trace_detail.is_empty());
    }
    let trace = selected.trace.clone();
    for _ in 0..8 {
        let model = app.debug_inspection_model();
        assert_eq!(
            model.trace, trace,
            "reading inspection must not append trace events"
        );
        assert_redacted(&model);
    }
    for intent in [
        DebuggerIntent::SelectFrame(usize::MAX),
        DebuggerIntent::SelectWatchPin(usize::MAX),
        DebuggerIntent::SelectTrace(usize::MAX),
        DebuggerIntent::SelectHistory(usize::MAX),
    ] {
        assert!(
            inspection_intent(&mut app, intent).is_err(),
            "retired list index accepted: {intent:?}"
        );
    }
    assert_eq!(runtime_snapshot(&app), runtime_before);
    assert_eq!(author_snapshot(&app, ids.asset), author_before);
    assert_eq!(paused_frames(&app).0, lease);
    assert!(
        app.application_run_ui
            .shared
            .borrow_mut()
            .as_mut()
            .unwrap()
            .host
            .take_outputs()
            .is_empty()
    );
}

fn pin_source(
    app: &CellEditor,
    lease: &DebugTaskLease,
    graph: GraphId,
    node: NodeId,
) -> SourceLocation {
    app.authorize_debug_access(DebugAccess::Inspect).unwrap();
    let shared = app.application_run_ui.shared.borrow();
    shared
        .as_ref()
        .unwrap()
        .run
        .session()
        .debug_pin_sites(lease.task.instance)
        .unwrap()
        .into_iter()
        .find(|site| site.source.graph == graph && site.source.node == Some(node) && !site.input)
        .unwrap()
        .source
}

fn watch(
    app: &CellEditor,
    lease: &DebugFrameLease,
    source: &SourceLocation,
) -> ::blueprint::DebugPinSnapshot {
    app.authorize_debug_access(DebugAccess::Inspect).unwrap();
    let shared = app.application_run_ui.shared.borrow();
    shared
        .as_ref()
        .unwrap()
        .run
        .session()
        .debug_watch(lease, source, DebugSnapshotLimits::default())
        .unwrap()
}

fn live_trace(app: &CellEditor, lease: &DebugTaskLease) -> ::blueprint::DebugTraceSnapshot {
    app.authorize_debug_access(DebugAccess::Inspect).unwrap();
    let shared = app.application_run_ui.shared.borrow();
    shared
        .as_ref()
        .unwrap()
        .run
        .session()
        .debug_trace(lease, 1024, 256 * 1024)
        .unwrap()
}

fn advance(app: &mut CellEditor, command: DebugCommand) {
    let proof = app.authorize_debug_access(DebugAccess::Control).unwrap();
    let lease = paused_frames(app).0;
    app.debug_control_with_lease(proof, &lease, command)
        .unwrap();
    for _ in 0..128 {
        app.poll_runtime_debugger();
        let selection = app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .session()
            .debug_selection();
        if selection
            .as_ref()
            .is_some_and(|lease| lease.core_pause_generation.is_some())
            || selection.is_none()
        {
            return;
        }
        std::thread::yield_now();
    }
    panic!("real invocation did not settle at its next debug boundary");
}

fn assert_loop_trace(trace: &::blueprint::DebugTraceSnapshot, ids: &FixtureIds) {
    assert!(
        trace.enabled,
        "capture must be installed before the first tick"
    );
    assert!(
        trace
            .events
            .windows(2)
            .all(|events| events[0].sequence < events[1].sequence)
    );
    assert!(trace.events.iter().all(|event| {
        event.cursor.source.owner.project == ids.project.into_raw()
            && event.cursor.source.owner.resource == ids.asset.into_raw()
            && event.cursor.source.owner.definition == ids.definition
            && event.cursor.source.node.is_some()
    }));
    assert!(
        trace
            .events
            .iter()
            .any(|event| event.cursor.phase == DebugPhase::BeforeNode)
    );
    assert!(
        trace
            .events
            .iter()
            .any(|event| event.cursor.phase == DebugPhase::CallEnter)
    );
    assert!(
        trace
            .events
            .iter()
            .filter(|event| {
                event.cursor.source.graph == ids.outer
                    && event.cursor.source.node == Some(ids.branch)
                    && event.cursor.phase == DebugPhase::BeforeNode
            })
            .count()
            >= 3,
        "the bounded authored loop must retain three real branch visits"
    );
}

#[test]
fn p4_completed_history_never_borrows_same_program_live_watch_and_allows_removal() {
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Success);
    start(&mut app);
    // Two genuine invocations of the same frozen program in one RunSession:
    // the first finishes, the second pauses with a cached Add output.
    app.authorize_debug_access(DebugAccess::Control).unwrap();
    {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let run = &mut shared.as_mut().unwrap().run;
        let instance = run.root_instance().unwrap();
        assert_eq!(run.session_mut().start_startup(instance).unwrap().len(), 1);
    }
    tick_until_pause(&mut app, ids.inner, ids.divide);
    let first = paused_frames(&app).0.scope;
    advance(&mut app, DebugCommand::Continue);
    tick_until_pause(&mut app, ids.main, ids.print);
    advance(&mut app, DebugCommand::Continue);
    tick_until_pause(&mut app, ids.inner, ids.divide);
    let (live, frames) = paused_frames(&app);
    assert_eq!(first.instance, live.scope.instance);
    assert_ne!(first.invocation, live.scope.invocation);
    let before = runtime_snapshot(&app);
    let author_before = author_snapshot(&app, ids.asset);
    let frame = frames
        .frames
        .iter()
        .position(|frame| frame.graph == ids.inner)
        .unwrap();
    inspection_intent(&mut app, DebuggerIntent::SelectFrame(frame)).unwrap();
    let model = app.debug_inspection_model();
    assert!(model.can_watch);
    let source = pin_source(&app, &live, ids.inner, ids.add);
    let state = &app.debugger_ui.inspection;
    let pin = state
        .pins
        .iter()
        .position(|pin| pin.source == source)
        .unwrap();
    let history = state
        .history
        .iter()
        .position(|entry| {
            entry.lease.scope == first && matches!(entry.state, DebugTargetState::Completed)
        })
        .unwrap();
    inspection_intent(&mut app, DebuggerIntent::SelectWatchPin(pin)).unwrap();
    inspection_intent(&mut app, DebuggerIntent::AddWatch).unwrap();
    let live_watch = app.debug_inspection_model();
    assert!(live_watch.watch_detail.contains("已缓存"));
    assert!(live_watch.watch_detail.contains("44"));
    inspection_intent(&mut app, DebuggerIntent::SelectHistory(history)).unwrap();
    let retained = app.debug_inspection_model();
    assert!(!retained.can_watch && retained.pin_choices.is_empty());
    assert!(inspection_intent(&mut app, DebuggerIntent::AddWatch).is_err());
    assert!(retained.watches[0].ends_with("不可用"));
    assert!(retained.watch_detail.contains("所选历史现场未保留"));
    inspection_intent(&mut app, DebuggerIntent::InspectLive).unwrap();
    assert_eq!(
        app.debug_inspection_model().watch_detail,
        live_watch.watch_detail
    );
    inspection_intent(&mut app, DebuggerIntent::SelectHistory(history)).unwrap();
    app.debug_inspection_model();
    inspection_intent(&mut app, DebuggerIntent::RemoveWatch).unwrap();
    assert!(app.debug_inspection_model().watches.is_empty());
    assert_eq!(paused_frames(&app).0, live);
    assert_eq!(runtime_snapshot(&app), before);
    assert_eq!(author_snapshot(&app, ids.asset), author_before);
}

#[test]
fn p4_pin_watch_never_evaluates_rejects_foreign_identity_and_reads_cached_value_after_step() {
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Success);
    start(&mut app);
    tick_until_pause(&mut app, ids.inner, ids.divide);
    let (task, snapshot) = paused_frames(&app);
    let inner = snapshot
        .frames
        .iter()
        .find(|frame| frame.graph == ids.inner)
        .unwrap();
    let selected = DebugFrameLease {
        task: task.clone(),
        frame: inner.frame,
    };
    // A pure node's BeforeNode checkpoint follows operand preparation.
    // Add is already computed here; Divide's own output remains unevaluated.
    let source = pin_source(&app, &task, ids.inner, ids.divide);
    assert_eq!(source.pin, Some(ids.result_pin));
    let add_source = pin_source(&app, &task, ids.inner, ids.add);
    let runtime_before = runtime_snapshot(&app);
    let author_before = author_snapshot(&app, ids.asset);
    let trace_before = live_trace(&app, &task);
    assert_loop_trace(&trace_before, &ids);
    let initial = watch(&app, &selected, &source);
    assert_eq!(initial.state, DebugPinState::NotEvaluated);
    assert_eq!(
        initial.value, None,
        "a watch must not compute Divide on demand"
    );
    assert_eq!(initial.source, source);
    assert_eq!(initial.frame, inner.frame);
    let add_before = watch(&app, &selected, &add_source);
    assert_eq!(add_before.state, DebugPinState::Cached);
    assert_eq!(add_before.value, Some(::blueprint::Value::Float(44.)));
    for _ in 0..8 {
        assert_eq!(watch(&app, &selected, &source), initial);
        assert_eq!(watch(&app, &selected, &add_source), add_before);
        let trace = live_trace(&app, &task);
        assert_eq!(trace.events, trace_before.events);
        assert_eq!(trace.total, trace_before.total);
        assert_eq!(trace.dropped, trace_before.dropped);
    }
    app.authorize_debug_access(DebugAccess::Inspect).unwrap();
    {
        let shared = app.application_run_ui.shared.borrow();
        let session = shared.as_ref().unwrap().run.session();
        let parent = snapshot
            .frames
            .iter()
            .find(|frame| frame.graph == ids.outer)
            .unwrap();
        let wrong_frame = DebugFrameLease {
            task: task.clone(),
            frame: parent.frame,
        };
        assert!(
            session
                .debug_watch(&wrong_frame, &source, DebugSnapshotLimits::default())
                .is_err()
        );
        let missing_frame = DebugFrameLease {
            task: task.clone(),
            frame: SystemIdGenerator.generate(),
        };
        assert!(
            session
                .debug_watch(&missing_frame, &source, DebugSnapshotLimits::default())
                .is_err()
        );
        let mut foreign = source.clone();
        foreign.owner.resource = SystemIdGenerator.generate::<db::AssetId>().into_raw();
        assert!(
            session
                .debug_watch(&selected, &foreign, DebugSnapshotLimits::default())
                .is_err()
        );
        let mut foreign_pin = source.clone();
        foreign_pin.pin = Some(SystemIdGenerator.generate());
        assert!(
            session
                .debug_watch(&selected, &foreign_pin, DebugSnapshotLimits::default())
                .is_err()
        );
        let mut foreign_port = source.clone();
        foreign_port.port = Some(SystemIdGenerator.generate());
        assert!(
            session
                .debug_watch(&selected, &foreign_port, DebugSnapshotLimits::default())
                .is_err()
        );
        let mut retired = selected.clone();
        retired.task.query_epoch += 1;
        assert!(
            session
                .debug_watch(&retired, &source, DebugSnapshotLimits::default())
                .is_err()
        );
    }
    assert_eq!(runtime_snapshot(&app), runtime_before);
    assert_eq!(author_snapshot(&app, ids.asset), author_before);
    assert!(
        app.application_run_ui
            .shared
            .borrow_mut()
            .as_mut()
            .unwrap()
            .host
            .take_outputs()
            .is_empty()
    );

    let mut cached = false;
    for _ in 0..64 {
        advance(&mut app, DebugCommand::StepInto);
        let (current, frames) = paused_frames(&app);
        let Some(frame) = frames.frames.iter().find(|frame| frame.graph == ids.inner) else {
            panic!("Inner returned before its evaluated Divide could be inspected");
        };
        let selected = DebugFrameLease {
            task: current,
            frame: frame.frame,
        };
        let value = watch(&app, &selected, &source);
        if value.state == DebugPinState::Cached {
            assert_eq!(value.value, Some(::blueprint::Value::Float(22.)));
            let runtime_after_step = runtime_snapshot(&app);
            let trace_after_step = live_trace(&app, &selected.task);
            for _ in 0..8 {
                assert_eq!(watch(&app, &selected, &source), value);
                assert_eq!(watch(&app, &selected, &add_source), add_before);
                let trace = live_trace(&app, &selected.task);
                assert_eq!(trace.events, trace_after_step.events);
                assert_eq!(trace.total, trace_after_step.total);
                assert_eq!(trace.dropped, trace_after_step.dropped);
            }
            assert_eq!(runtime_snapshot(&app), runtime_after_step);
            assert_eq!(author_snapshot(&app, ids.asset), author_before);
            cached = true;
            break;
        }
    }
    assert!(
        cached,
        "actual stepping must populate the runtime Pin cache"
    );
    app.authorize_debug_access(DebugAccess::Inspect).unwrap();
    {
        let shared = app.application_run_ui.shared.borrow();
        let session = shared.as_ref().unwrap().run.session();
        assert!(
            session
                .debug_watch(&selected, &source, DebugSnapshotLimits::default())
                .is_err(),
            "old pause generation accepted after real stepping"
        );
    }
    advance(&mut app, DebugCommand::Continue);
    tick_until_pause(&mut app, ids.main, ids.print);
    let (task, frames) = paused_frames(&app);
    assert_eq!(
        frames.frames.len(),
        1,
        "both nested functions must really return"
    );
    let main_frame = DebugFrameLease {
        task: task.clone(),
        frame: frames.frames[0].frame,
    };
    let return_source = {
        app.authorize_debug_access(DebugAccess::Inspect).unwrap();
        let shared = app.application_run_ui.shared.borrow();
        shared
            .as_ref()
            .unwrap()
            .run
            .session()
            .debug_pin_sites(task.task.instance)
            .unwrap()
            .into_iter()
            .find(|site| site.source.graph == ids.main && !site.input && site.source.port.is_some())
            .unwrap()
            .source
    };
    let returned = watch(&app, &main_frame, &return_source);
    assert_eq!(returned.state, DebugPinState::Cached);
    assert_eq!(returned.value, Some(::blueprint::Value::Float(30.)));
    advance(&mut app, DebugCommand::Continue);
    let mut printed = Vec::new();
    {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        for attempt in 0..128 {
            live.run.tick(Duration::ZERO, &mut live.host).unwrap();
            printed.extend(live.host.take_outputs());
            if live.run.observe().tasks == 0 {
                break;
            }
            assert!(
                attempt < 127,
                "successful current-format graph did not finish"
            );
        }
        assert_eq!(live.run.observe().faulted_instances, 0);
    }
    assert!(
        printed.iter().any(
            |message| message.channel == RuntimeMessageChannel::Console && message.text == "30"
        )
    );
    assert_eq!(author_snapshot(&app, ids.asset), author_before);
}

#[test]
fn p4_source_buttons_follow_their_own_selection_without_cross_tab_fallback() {
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Success);
    start(&mut app);
    tick_until_pause(&mut app, ids.inner, ids.divide);
    let runtime_before = runtime_snapshot(&app);
    let author_before = author_snapshot(&app, ids.asset);
    let model = app.debug_inspection_model();
    assert!(model.can_reveal_trace && model.can_reveal_frame);
    let state = &app.debugger_ui.inspection;
    let trace_node = state.trace[model.selected_trace.unwrap()]
        .cursor
        .source
        .node
        .unwrap();
    let (index, frame_node) = state
        .frames
        .iter()
        .enumerate()
        .find_map(|(index, frame)| {
            let node = frame.source.as_ref()?.node?;
            (node != trace_node).then_some((index, node))
        })
        .unwrap();
    inspection_intent(&mut app, DebuggerIntent::SelectFrame(index)).unwrap();
    // No previous SelectTrace event: the visible, default last entry must work.
    inspection_intent(
        &mut app,
        DebuggerIntent::RevealSource(DebugSourceTarget::Trace),
    )
    .unwrap();
    assert_eq!(
        app.debugger_ui
            .inspection
            .source_view
            .as_ref()
            .unwrap()
            .node,
        trace_node
    );
    app.retire_inspection_source();
    inspection_intent(
        &mut app,
        DebuggerIntent::SelectTrace(model.selected_trace.unwrap()),
    )
    .unwrap();
    inspection_intent(
        &mut app,
        DebuggerIntent::RevealSource(DebugSourceTarget::Frame),
    )
    .unwrap();
    assert_eq!(
        app.debugger_ui
            .inspection
            .source_view
            .as_ref()
            .unwrap()
            .node,
        frame_node
    );
    app.retire_inspection_source();
    for target in [DebugSourceTarget::Wait, DebugSourceTarget::Fault] {
        assert!(inspection_intent(&mut app, DebuggerIntent::RevealSource(target)).is_err());
        assert!(app.debugger_ui.inspection.source_view.is_none());
    }
    assert_eq!(runtime_snapshot(&app), runtime_before);
    assert_eq!(author_snapshot(&app, ids.asset), author_before);
}

#[test]
fn p4_app_frame_selection_rejects_a_retired_pause_generation() {
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Success);
    start(&mut app);
    tick_until_pause(&mut app, ids.inner, ids.divide);
    let model = app.debug_inspection_model();
    let index = model.selected_frame.unwrap_or(0);
    let (lease, _) = paused_frames(&app);
    // Advance the sole Runtime directly under fresh App Control authorization.
    // Deliberately leave the retained App projection on the old pause generation.
    app.authorize_debug_access(DebugAccess::Control).unwrap();
    {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        let report = live
            .run
            .session_mut()
            .debug_control(&lease, DebugCommand::StepInto, &mut live.host)
            .unwrap();
        assert!(
            report.install.is_none(),
            "stepping this pure calculation needs no Host effect"
        );
    }
    let runtime_before = runtime_snapshot(&app);
    let author_before = author_snapshot(&app, ids.asset);
    assert!(inspection_intent(&mut app, DebuggerIntent::SelectFrame(index)).is_err());
    for source in [DebugSourceTarget::Frame, DebugSourceTarget::Trace] {
        assert!(inspection_intent(&mut app, DebuggerIntent::RevealSource(source)).is_err());
    }
    assert_eq!(runtime_snapshot(&app), runtime_before);
    assert_eq!(author_snapshot(&app, ids.asset), author_before);
    assert!(
        app.application_run_ui
            .shared
            .borrow_mut()
            .as_mut()
            .unwrap()
            .host
            .take_outputs()
            .is_empty()
    );
}

#[test]
fn p4_fault_history_retains_actual_source_callstack_and_values_after_task_removal() {
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::DivideByZero);
    start(&mut app);
    tick_until_pause(&mut app, ids.inner, ids.divide);
    let old_task = paused_frames(&app).0;
    advance(&mut app, DebugCommand::Continue);
    {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        for attempt in 0..128 {
            live.run.tick(Duration::ZERO, &mut live.host).unwrap();
            assert!(
                live.host.take_outputs().is_empty(),
                "PrintString must not execute after Divide failed"
            );
            if live.run.observe().tasks == 0 {
                break;
            }
            assert!(attempt < 127, "faulted invocation was not retired");
        }
        let observation = live.run.observe();
        assert!(
            observation.diagnostics.iter().any(|error| {
                error.scope.as_deref() == Some(&old_task.scope)
                    && error.message.to_ascii_lowercase().contains("zero")
            }),
            "the actual faulting invocation must produce a scoped diagnostic"
        );
        assert!(
            live.run
                .session()
                .debug_targets(live.run.session().limits().tasks)
                .unwrap()
                .iter()
                .all(|target| target.task != old_task.task)
        );
        assert!(
            live.run
                .session()
                .debug_frames(&old_task, DebugSnapshotLimits::default())
                .is_err()
        );
    }
    app.authorize_debug_access(DebugAccess::Inspect).unwrap();
    let (history_index, history_lease, fault_before, trace_before) = {
        let shared = app.application_run_ui.shared.borrow();
        let session = shared.as_ref().unwrap().run.session();
        let history = session.debug_history(32).unwrap();
        let (index, entry) = history
            .iter()
            .enumerate()
            .find(|(_, entry)| entry.lease.scope == old_task.scope)
            .unwrap();
        assert!(matches!(entry.state, DebugTargetState::Faulted));
        let code = entry.code_source.unwrap();
        assert_eq!(code.resource.project, ids.project.into_raw());
        assert_eq!(code.resource.resource, ids.asset.into_raw());
        assert_eq!(code.definition, ids.definition);
        let fault = session
            .debug_history_fault(&entry.lease, DebugSnapshotLimits::default())
            .unwrap();
        assert_eq!(fault.scope, old_task.scope);
        assert_eq!(fault.definition_source, Some(code));
        let source = fault.source.as_ref().unwrap();
        assert_eq!(source.graph, ids.inner);
        assert_eq!(source.node, Some(ids.divide));
        assert!(
            fault.message.to_ascii_lowercase().contains("zero"),
            "{fault:?}"
        );
        assert!(
            fault.frames.len() >= 3,
            "fault capture must precede frame cleanup"
        );
        assert!(fault.frames.iter().any(|frame| frame.graph == ids.main));
        assert!(fault.frames.iter().any(|frame| frame.graph == ids.outer));
        let inner = fault
            .frames
            .iter()
            .find(|frame| frame.graph == ids.inner)
            .unwrap();
        assert!(
            inner
                .arguments
                .iter()
                .any(|value| value.name == "denominator"
                    && value.value == Some(::blueprint::Value::Float(0.)))
        );
        assert!(
            inner
                .locals
                .iter()
                .any(|value| value.name == "inner_scratch"
                    && value.value == Some(::blueprint::Value::Float(42.)))
        );
        assert!(
            fault
                .pins
                .iter()
                .any(|pin| pin.source.node == Some(ids.divide)
                    && pin.value == Some(::blueprint::Value::Float(44.)))
        );
        assert!(
            fault
                .pins
                .iter()
                .any(|pin| pin.source.node == Some(ids.divide)
                    && pin.value == Some(::blueprint::Value::Float(0.)))
        );
        let trace = session
            .debug_history_trace(&entry.lease, 1024, 256 * 1024)
            .unwrap();
        assert_loop_trace(&trace, &ids);
        let mut retired = entry.lease;
        retired.generation += 1;
        assert!(
            session
                .debug_history_fault(&retired, DebugSnapshotLimits::default())
                .is_err()
        );
        assert!(
            session
                .debug_history_trace(&retired, 1024, 256 * 1024)
                .is_err()
        );
        (index, entry.lease, format!("{fault:?}"), trace)
    };
    let runtime_before = runtime_snapshot(&app);
    let author_before = author_snapshot(&app, ids.asset);
    let directory = app.debug_inspection_model();
    assert!(!directory.history.is_empty());
    inspection_intent(&mut app, DebuggerIntent::SelectHistory(history_index)).unwrap();
    let selected = app.debug_inspection_model();
    assert_eq!(selected.selected_history, Some(history_index));
    assert!(!selected.fault.is_empty());
    assert!(selected.can_reveal_fault && !selected.can_reveal_wait);
    // The original invocation is already gone. Its saved Divide operands,
    // not all graph Pins, are the available choices for this exact inner frame.
    let fault = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .session()
        .debug_history_fault(&history_lease, DebugSnapshotLimits::default())
        .unwrap();
    let inner_index = fault
        .frames
        .iter()
        .position(|frame| frame.graph == ids.inner)
        .unwrap();
    let inner = &fault.frames[inner_index];
    inspection_intent(&mut app, DebuggerIntent::SelectFrame(inner_index)).unwrap();
    let projected = app.debug_inspection_model();
    let expected = fault
        .pins
        .iter()
        .filter(|pin| {
            pin.frame == inner.frame && pin.state == DebugPinState::Cached && pin.value.is_some()
        })
        .collect::<Vec<_>>();
    let choices = &app.debugger_ui.inspection.pins;
    assert!(projected.can_watch);
    assert_eq!(choices.len(), expected.len());
    assert!(choices.iter().all(|site| {
        expected
            .iter()
            .any(|pin| pin.source == site.source && pin.ty == site.ty)
    }));
    let operand = expected
        .iter()
        .find(|pin| {
            pin.source.node == Some(ids.divide) && pin.value == Some(::blueprint::Value::Float(44.))
        })
        .unwrap();
    let choice = choices
        .iter()
        .position(|pin| pin.source == operand.source)
        .unwrap();
    inspection_intent(&mut app, DebuggerIntent::SelectWatchPin(choice)).unwrap();
    inspection_intent(&mut app, DebuggerIntent::AddWatch).unwrap();
    let historical_watch = app.debug_inspection_model();
    assert_eq!(historical_watch.watches.len(), 1);
    assert!(historical_watch.watch_detail.contains("已缓存"));
    assert!(historical_watch.watch_detail.contains("44"));
    assert_redacted(&historical_watch);
    let caller = app
        .debugger_ui
        .inspection
        .frames
        .iter()
        .position(|frame| frame.graph == ids.main)
        .unwrap();
    inspection_intent(&mut app, DebuggerIntent::SelectFrame(caller)).unwrap();
    assert!(inspection_intent(&mut app, DebuggerIntent::AddWatch).is_err());
    let caller_model = app.debug_inspection_model();
    assert_eq!(caller_model.watch_detail, historical_watch.watch_detail);
    assert!(app.debugger_ui.inspection.pins.iter().all(|pin| {
        pin.source != operand.source
            && fault.pins.iter().any(|captured| {
                captured.frame == fault.frames[caller].frame
                    && captured.state == DebugPinState::Cached
                    && captured.source == pin.source
            })
    }));
    inspection_intent(&mut app, DebuggerIntent::RemoveWatch).unwrap();
    assert!(app.debug_inspection_model().watches.is_empty());
    inspection_intent(
        &mut app,
        DebuggerIntent::RevealSource(DebugSourceTarget::Fault),
    )
    .unwrap();
    let view = app.debugger_ui.inspection.source_view.as_ref().unwrap();
    assert_eq!(
        (view.node, view.history, view.pause.as_ref()),
        (ids.divide, Some(history_lease), None)
    );
    app.retire_inspection_source();
    assert!(selected.frames.len() >= 3);
    assert!(!selected.trace.is_empty());
    assert_redacted(&selected);
    for _ in 0..8 {
        let model = app.debug_inspection_model();
        assert_eq!(model.fault, selected.fault);
        assert_eq!(model.trace, selected.trace);
        assert_redacted(&model);
        app.authorize_debug_access(DebugAccess::Inspect).unwrap();
        let shared = app.application_run_ui.shared.borrow();
        let session = shared.as_ref().unwrap().run.session();
        assert_eq!(
            format!(
                "{:?}",
                session
                    .debug_history_fault(&history_lease, DebugSnapshotLimits::default())
                    .unwrap()
            ),
            fault_before
        );
        let trace = session
            .debug_history_trace(&history_lease, 1024, 256 * 1024)
            .unwrap();
        assert_eq!(trace.events, trace_before.events);
        assert_eq!(trace.total, trace_before.total);
    }
    assert_eq!(runtime_snapshot(&app), runtime_before);
    assert_eq!(author_snapshot(&app, ids.asset), author_before);
    assert!(
        app.application_run_ui
            .shared
            .borrow_mut()
            .as_mut()
            .unwrap()
            .host
            .take_outputs()
            .is_empty()
    );
}

#[test]
fn p4_keep_two_current_format_native_qa_projects_when_requested() {
    if std::env::var("CELL_BLUEPRINT_DEBUG_P4_QA_KEEP").as_deref() != Ok("1") {
        return;
    }
    for kind in [FixtureKind::Success, FixtureKind::DivideByZero] {
        let Fixture {
            directory,
            mut app,
            ids,
        } = fixture(kind);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(outcome) = app.project_controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
                app.apply_project_outcome(outcome);
            }
            let status = app.project_controller.breakpoint_persistence_status();
            assert!(status.error.is_none(), "{status:?}");
            if status.saved_generation == status.generation {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "personal breakpoints did not persist: {status:?}"
            );
            std::thread::yield_now();
        }
        eprintln!(
            "P4_QA kind={} project={} user_state={} ids={ids:?}",
            kind.label(),
            directory
                .path()
                .join(format!("p4-{}.cell", kind.label()))
                .display(),
            directory.path().join("user-state").display()
        );
        drop(app);
        let _retained = directory.keep();
    }
}

fn p4_current_author(app: &CellEditor, asset: db::AssetId) -> ProjectAuthorDocument {
    let session = app.project_controller.application_run_source().unwrap().0;
    author(&session, asset)
}

fn p4_assert_main_result_wire(document: &ProjectAuthorDocument, ids: &FixtureIds) {
    let program = blueprint_editor::decode_program(&document.document.bytes).unwrap();
    assert_eq!(program.main_graph, ids.main);
    let definition = program.attachment.inline_definition().unwrap();
    assert_eq!(definition.id, ids.definition);
    let data = definition.graph(ids.main).unwrap();
    assert_eq!(
        data.nodes.len(),
        5,
        "main must retain all five authored nodes"
    );
    assert_eq!(
        data.connections.len(),
        5,
        "main lost an authored connection"
    );
    let named = |name: &str| data.nodes.iter().find(|node| node.title == name).unwrap();
    let begin = data
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::BeginPlay)
        .unwrap();
    let call = named("P4 Call Outer");
    let forty = named("P4 argument forty");
    let denominator = named("P4 denominator");
    let print = named("P4 Print result");
    assert_eq!(print.id, ids.print);
    let NodeProperty::Export(Some(export)) = call.property else {
        panic!("Call Outer lost its typed export binding");
    };
    let interface = definition
        .interfaces
        .iter()
        .find(|item| item.id == export)
        .unwrap();
    assert_eq!(interface.graph, Some(ids.outer));
    assert_eq!(interface.inputs.len(), 2);
    assert_eq!(interface.outputs.len(), 1);
    let edge = |from: NodeId, output: &str, to: NodeId, input: &str| ConnectionData {
        from_node: from,
        from_pin: pin(definition, ids.main, from, output),
        to_node: to,
        to_pin: pin(definition, ids.main, to, input),
    };
    let result = edge(
        call.id,
        &interface.outputs[0].id.to_string(),
        print.id,
        "value",
    );
    let from = call.pin(call.pin_index(result.from_pin).unwrap()).unwrap();
    let to = print.pin(print.pin_index(result.to_pin).unwrap()).unwrap();
    assert_eq!(from.port, Some(interface.outputs[0].id));
    assert_eq!(from.direction, blueprint_editor::PinDirection::Output);
    assert_eq!(from.data_type, PinType::Number);
    assert_eq!(to.direction, blueprint_editor::PinDirection::Input);
    assert_eq!(to.data_type, PinType::String);
    assert_eq!(to.id.as_ref(), "value");
    assert!(to.data_type.accepts(from.data_type));
    for expected in [
        edge(begin.id, "then", call.id, "exec"),
        edge(
            forty.id,
            "value",
            call.id,
            &interface.inputs[0].id.to_string(),
        ),
        edge(
            denominator.id,
            "value",
            call.id,
            &interface.inputs[1].id.to_string(),
        ),
        edge(call.id, "then", print.id, "exec"),
        result,
    ] {
        assert!(
            data.connections.contains(&expected),
            "missing exact typed edge {expected:?}"
        );
    }
}

fn p4_assert_unchanged_authority(
    app: &CellEditor,
    ids: &FixtureIds,
    before: &ProjectAuthorDocument,
    history: &cell_project::ProjectHistoryState,
    stage: &str,
) {
    let current = p4_current_author(app, ids.asset);
    assert_eq!(
        &current, before,
        "author bytes/identity/revisions/dirty changed at {stage}"
    );
    assert_eq!(
        &app.project_controller.history_state_for_test(),
        history,
        "author history changed at {stage}"
    );
    p4_assert_main_result_wire(&current, ids);
    if let Some(snapshot) = app
        .project_controller
        .blueprint_snapshot()
        .filter(|snapshot| snapshot.asset == ids.asset)
    {
        let program = blueprint_editor::decode_program(&current.document.bytes).unwrap();
        let definition = program.attachment.inline_definition().unwrap();
        let blueprint_editor::GraphTarget::Definition {
            definition: selected_definition,
            graph,
        } = snapshot.graph;
        assert_eq!(selected_definition, ids.definition);
        assert_eq!(snapshot.project_revision, before.project_revision);
        assert!(
            !snapshot.dirty,
            "view navigation dirtied author document at {stage}"
        );
        assert_eq!(
            snapshot.document.to_graph_data().unwrap().connections,
            definition.graph(graph).unwrap().connections,
            "view connections diverged from Project authority at {stage}"
        );
    }
    eprintln!(
        "P4_NATIVE_REGRESSION stage={stage} main_nodes=5 main_edges=5 project_revision={:?} document_revision={} saved={:?} history={history:?}",
        current.project_revision, current.document.revision, current.saved_revision
    );
}

fn p4_wait_saved_personal_configuration(app: &mut CellEditor) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(outcome) = app.project_controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        let status = app.project_controller.breakpoint_persistence_status();
        assert!(status.error.is_none(), "{status:?}");
        if status.generation.is_some() && status.saved_generation == status.generation {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "personal configuration did not persist: {status:?}"
        );
        std::thread::yield_now();
    }
}

fn p4_select_author_graph(app: &mut CellEditor, ids: &FixtureIds, graph: GraphId) {
    let select = app
        .declarative
        .output()
        .id("blueprint-graph-select")
        .unwrap();
    let key = app
        .declarative
        .runtime()
        .scene()
        .with_widget(select, |widget| {
            let select = widget.as_any().downcast_ref::<eui::Select>().unwrap();
            let suffix = format!(":{graph}");
            select
                .options()
                .iter()
                .find(|option| option.value().ends_with(&suffix))
                .unwrap()
                .value()
                .to_owned()
        })
        .unwrap();
    assert!(app.process_graph_directory_action(
        &eui::UiAction::new(select, eui::UiActionKind::SelectionChanged).with_value(
            eui::UiActionValue::Selection {
                key: Some(eui::UiSelectionKey::Text(key)),
                index: 0,
            }
        )
    ));
    settle(app, None);
    assert_eq!(
        app.project_controller.blueprint_graph_target(),
        Some(blueprint_editor::GraphTarget::Definition {
            definition: ids.definition,
            graph
        })
    );
}

fn p4_close_revealed_source(app: &mut CellEditor) {
    let close = app
        .debugger_ui
        .inspection
        .source_view
        .as_ref()
        .expect("RevealSource did not create its read-only view")
        .close;
    assert!(app.shared_event_action(&eui::UiAction::new(close, eui::UiActionKind::Activated)));
    assert!(
        app.shared_event_navigation.views.is_none(),
        "close intent did not close the source view"
    );
    settle(app, None);
}

fn p4_close_author_tab(app: &mut CellEditor, ids: &FixtureIds) {
    let size = math::Vec2::new(1440., 1000.);
    let mut frame = app.update(&Default::default(), size);
    settle(app, None);
    let key = format!("{}/{}", ids.project, ids.asset);
    let source = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.editor_documents.tabs, |widget| {
            let mut source = None;
            widget.visit_all_children(&mut |child| {
                if let Some(tabs) = child.as_any().downcast_ref::<eui::TabView>()
                    && tabs
                        .pages()
                        .iter()
                        .any(|page| page.key() == Some(key.as_str()))
                {
                    source = Some(child.id());
                }
            });
            source
        })
        .flatten()
        .expect("author TabView was not mounted");
    frame.actions = vec![
        eui::UiAction::new(source, eui::UiActionKind::CloseRequested).with_value(
            eui::UiActionValue::Selection {
                key: Some(eui::UiSelectionKey::Text(key.clone())),
                index: 0,
            },
        ),
    ];
    app.process_frame(frame, size);
    settle(app, None);
    let still_open = app
        .declarative
        .runtime()
        .scene()
        .with_widget(app.editor_documents.tabs, |widget| {
            let mut found = false;
            widget.visit_all_children(&mut |child| {
                if let Some(tabs) = child.as_any().downcast_ref::<eui::TabView>() {
                    found |= tabs
                        .pages()
                        .iter()
                        .any(|page| page.key() == Some(key.as_str()));
                }
            });
            found
        })
        .unwrap();
    assert!(
        !still_open,
        "author CloseRequested did not close the document view"
    );
}

#[test]
fn p4_native_regression_save_close_reopen_preserves_main_result_wire_and_prints_30() {
    let Fixture {
        directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Success);
    let generation = app
        .project_controller
        .breakpoint_configuration()
        .unwrap()
        .generation();
    app.project_controller
        .clear_breakpoints(ids.project, generation)
        .unwrap();
    p4_wait_saved_personal_configuration(&mut app);
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let saved = p4_current_author(&app, ids.asset);
    p4_assert_main_result_wire(&saved, &ids);
    eprintln!(
        "P4_NATIVE_REGRESSION reopen_project={} ids={ids:?}",
        directory.path().join("p4-success.cell").display()
    );
    let outcome = app.project_controller.close_project();
    settle(&mut app, Some(outcome));
    let outcome = app
        .project_controller
        .open_project(ProjectSelection::NativePath(
            directory
                .path()
                .join("p4-success.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    open(&mut app, ids.asset);
    ready_configuration(&mut app);
    let reopened = p4_current_author(&app, ids.asset);
    assert_eq!(reopened.project, saved.project);
    assert_eq!(reopened.asset, saved.asset);
    assert_eq!(reopened.project_revision, saved.project_revision);
    assert_eq!(reopened.saved_revision, saved.saved_revision);
    assert_eq!(
        reopened.document.bytes, saved.document.bytes,
        "saved author bytes changed during close/reopen"
    );
    p4_assert_main_result_wire(&reopened, &ids);
    p4_select_author_graph(&mut app, &ids, ids.main);
    let history = app.project_controller.history_state_for_test();
    p4_assert_unchanged_authority(&app, &ids, &reopened, &history, "reopened main");
    start(&mut app);
    let mut outputs = Vec::new();
    {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        assert!(
            live.run
                .session()
                .debug_policy(live.run.root_instance().unwrap())
                .unwrap()
                .breakpoints
                .is_empty(),
            "ordinary Run still has a personal breakpoint"
        );
        for attempt in 0..128 {
            live.run.tick(Duration::ZERO, &mut live.host).unwrap();
            outputs.extend(live.host.take_outputs());
            let observation = live.run.observe();
            assert_eq!(observation.faulted_instances, 0, "{observation:?}");
            assert_ne!(
                observation.state,
                RunState::Paused,
                "ordinary Run unexpectedly paused"
            );
            if observation.tasks == 0 {
                break;
            }
            assert!(attempt < 127, "ordinary Run did not finish");
        }
    }
    let console: Vec<_> = outputs
        .iter()
        .filter(|message| message.channel == RuntimeMessageChannel::Console)
        .map(|message| message.text.as_str())
        .collect();
    assert_eq!(
        console,
        vec!["30"],
        "ordinary Run must consume the connected numeric return"
    );
    assert!(
        outputs
            .iter()
            .filter(|message| message.channel == RuntimeMessageChannel::Console)
            .all(|message| message.source.graph == ids.main
                && message.source.node == Some(ids.print))
    );
    p4_assert_unchanged_authority(&app, &ids, &reopened, &history, "ordinary Run printed 30");
    eprintln!(
        "P4_NATIVE_REGRESSION saved/reopened main_nodes=5 main_edges=5 ordinary_console={console:?}"
    );
}

#[test]
fn p4_native_regression_reveal_frame_and_outer_trace_close_and_graph_selection_keep_authority() {
    let Fixture {
        directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Success);
    let before = p4_current_author(&app, ids.asset);
    let history = app.project_controller.history_state_for_test();
    p4_assert_main_result_wire(&before, &ids);
    eprintln!(
        "P4_NATIVE_REGRESSION reveal_project={} ids={ids:?}",
        directory.path().join("p4-success.cell").display()
    );
    start(&mut app);
    tick_until_pause(&mut app, ids.inner, ids.divide);
    let runtime_before = runtime_snapshot(&app);
    p4_assert_unchanged_authority(&app, &ids, &before, &history, "actual Inner pause");
    for graph in [ids.inner, ids.outer, ids.main] {
        let model = app.debug_inspection_model();
        assert!(model.can_inspect);
        let index = app
            .debugger_ui
            .inspection
            .frames
            .iter()
            .position(|frame| frame.graph == graph)
            .unwrap();
        inspection_intent(&mut app, DebuggerIntent::SelectFrame(index)).unwrap();
        inspection_intent(
            &mut app,
            DebuggerIntent::RevealSource(DebugSourceTarget::Frame),
        )
        .unwrap();
        settle(&mut app, None);
        let node = app
            .debugger_ui
            .inspection
            .source_view
            .as_ref()
            .unwrap()
            .node;
        let program = blueprint_editor::decode_program(&before.document.bytes).unwrap();
        assert!(
            program
                .attachment
                .inline_definition()
                .unwrap()
                .graph(graph)
                .unwrap()
                .nodes
                .iter()
                .any(|candidate| candidate.id == node),
            "frame RevealSource located a node in another graph"
        );
        p4_assert_unchanged_authority(&app, &ids, &before, &history, "frame RevealSource");
        p4_close_revealed_source(&mut app);
        p4_assert_unchanged_authority(&app, &ids, &before, &history, "close frame source");
    }
    p4_select_author_graph(&mut app, &ids, ids.main);
    let model = app.debug_inspection_model();
    assert!(!model.trace.is_empty());
    let trace_index = app
        .debugger_ui
        .inspection
        .trace
        .iter()
        .position(|record| {
            record.cursor.source.graph == ids.outer
                && record.cursor.source.node == Some(ids.branch)
                && record.cursor.phase == DebugPhase::BeforeNode
        })
        .expect("actual Outer loop trace missing");
    inspection_intent(&mut app, DebuggerIntent::SelectTrace(trace_index)).unwrap();
    inspection_intent(
        &mut app,
        DebuggerIntent::RevealSource(DebugSourceTarget::Trace),
    )
    .unwrap();
    settle(&mut app, None);
    assert_eq!(
        app.debugger_ui
            .inspection
            .source_view
            .as_ref()
            .unwrap()
            .node,
        ids.branch
    );
    assert_eq!(
        app.project_controller.blueprint_graph_target(),
        Some(blueprint_editor::GraphTarget::Definition {
            definition: ids.definition,
            graph: ids.main
        }),
        "Outer trace reveal replaced the author graph"
    );
    p4_assert_unchanged_authority(&app, &ids, &before, &history, "Outer trace RevealSource");
    p4_close_author_tab(&mut app, &ids);
    p4_assert_unchanged_authority(
        &app,
        &ids,
        &before,
        &history,
        "close author tab while source is revealed",
    );
    p4_close_revealed_source(&mut app);
    p4_assert_unchanged_authority(&app, &ids, &before, &history, "close Outer source");
    open(&mut app, ids.asset);
    for graph in [ids.outer, ids.inner, ids.main] {
        p4_select_author_graph(&mut app, &ids, graph);
        p4_assert_unchanged_authority(&app, &ids, &before, &history, "select author graph");
    }
    assert_eq!(
        runtime_snapshot(&app),
        runtime_before,
        "read-only view operations advanced the paused invocation"
    );
    assert!(
        app.application_run_ui
            .shared
            .borrow_mut()
            .as_mut()
            .unwrap()
            .host
            .take_outputs()
            .is_empty()
    );
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    p4_assert_unchanged_authority(
        &app,
        &ids,
        &before,
        &history,
        "save after read-only navigation",
    );
}

#[test]
fn debug_location_projection_never_falls_back_or_crosses_frozen_owners() {
    use super::InspectionUi;
    use ::blueprint::{
        DebugCursor, DebugFrameSnapshot, DebugTraceRecord, DefinitionSourceKey, FrozenResourceRef,
        InstanceHandle, InvocationScope, OwnerHandle, ResourceKind, ResourceVersion, SourceOwner,
    };

    let source = SourceLocation {
        owner: SourceOwner {
            project: SystemIdGenerator.generate::<db::ProjectId>().into_raw(),
            resource: SystemIdGenerator.generate::<db::AssetId>().into_raw(),
            definition: SystemIdGenerator.generate(),
        },
        graph: SystemIdGenerator.generate(),
        node: Some(SystemIdGenerator.generate()),
        pin: None,
        port: None,
    };
    let code = DefinitionSourceKey {
        resource: FrozenResourceRef {
            project: source.owner.project,
            resource: source.owner.resource,
            kind: ResourceKind::Blueprint,
            version: ResourceVersion::Published {
                revision: SystemIdGenerator
                    .generate::<db::AssetRevisionId>()
                    .into_raw(),
            },
        },
        definition: source.owner.definition,
    };
    let run = SystemIdGenerator.generate();
    let owner = OwnerHandle {
        run,
        owner: SystemIdGenerator.generate(),
        generation: 1,
    };
    let scope = InvocationScope {
        run,
        owner,
        instance: InstanceHandle {
            owner,
            instance: SystemIdGenerator.generate(),
            generation: 1,
        },
        invocation: SystemIdGenerator.generate(),
        task: SystemIdGenerator.generate(),
    };
    let frame = SystemIdGenerator.generate();
    let trace_source = SourceLocation {
        node: Some(SystemIdGenerator.generate()),
        ..source.clone()
    };
    let mut state = InspectionUi {
        code: Some(code),
        frames: vec![DebugFrameSnapshot {
            frame,
            graph: source.graph,
            entry: None,
            source: Some(source.clone()),
            arguments: vec![],
            locals: vec![],
            local_epoch: 0,
            outputs: vec![],
            temporaries: vec![],
            truncated: false,
        }],
        selected_frame: Some(frame),
        trace: vec![DebugTraceRecord {
            sequence: 7,
            steps_used: 1,
            cursor: DebugCursor {
                scope,
                frame,
                source: trace_source.clone(),
                runtime_node: "debug-test-trace".into(),
                ordinal: 1,
                phase: DebugPhase::BeforeNode,
            },
        }],
        selected_trace: Some(7),
        fault_source: Some(source.clone()),
        wait_source: Some(trace_source.clone()),
        ..InspectionUi::default()
    };
    assert_eq!(state.source_for(DebugSourceTarget::Frame), Some(&source));
    assert_eq!(
        state.source_for(DebugSourceTarget::Trace),
        Some(&trace_source)
    );
    assert!(state.source_for(DebugSourceTarget::Fault).is_none());
    assert!(state.source_for(DebugSourceTarget::Wait).is_none());

    state.selected_history = Some(cell_runtime::DebugHistoryLease {
        scope,
        generation: 2,
    });
    state.selected_trace = Some(8);
    assert_eq!(state.source_for(DebugSourceTarget::Fault), Some(&source));
    assert!(state.source_for(DebugSourceTarget::Trace).is_none());
    assert!(state.source_for(DebugSourceTarget::Wait).is_none());

    state.frames[0].source.as_mut().unwrap().owner.resource =
        SystemIdGenerator.generate::<db::AssetId>().into_raw();
    assert!(state.source_for(DebugSourceTarget::Frame).is_none());
}
