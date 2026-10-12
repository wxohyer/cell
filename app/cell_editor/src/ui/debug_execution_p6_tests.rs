//! P6 current-format App matrix, isolated author state and retained portable QA.
//! Baseline provided by Main: 2fe233820f083d2a7999b50b069d7450a3bfd60c.
//! No legacy executor, synthetic CompiledProgram or production settings mutation.
use super::blueprint_tests::{create_asset, open, settle};
use super::debugger::DebugAccess;
use super::*;
use crate::command::ProjectSelection;
use crate::debug_breakpoints::{BreakpointRecord, BreakpointTarget};
use crate::project_controller::ProjectAssetTemplate;
use ::blueprint::{DebugCommand, DebugSnapshotLimits, RuntimeMessageChannel};
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectDomainAssetReference,
};
use cell_runtime::{DebugTaskLease, RunState};
use cell_storage::OperationContext;
use eui_winit::{EuiApplication, PlatformKind};
use std::time::{Duration, Instant};

const ARTIFACT_ROOT: &str = "/Volumes/App/codex/cell-blueprint-debugging-20261012/p6";
const WAIT: Duration = Duration::from_millis(250);
const READY_WAIT: Duration = Duration::from_millis(1);

#[derive(Clone, Copy, Debug)]
enum FixtureKind {
    Function,
    Task,
    NestedFunction,
}
impl FixtureKind {
    fn label(self) -> &'static str {
        match self {
            Self::Function => "function",
            Self::Task => "task",
            Self::NestedFunction => "nested-function",
        }
    }
    fn interface(self) -> InterfaceKind {
        match self {
            Self::Function | Self::NestedFunction => InterfaceKind::Function,
            Self::Task => InterfaceKind::Task,
        }
    }
}

#[derive(Debug)]
struct FixtureIds {
    project: db::ProjectId,
    caller: db::AssetId,
    child: db::AssetId,
    leaf: db::AssetId,
    caller_definition: DefinitionId,
    child_definition: DefinitionId,
    main: GraphId,
    body: GraphId,
    call: NodeId,
    print: NodeId,
    body_stop: NodeId,
    host_create: Option<NodeId>,
    ready_owners: usize,
}
struct Fixture {
    directory: tempfile::TempDir,
    app: CellEditor,
    ids: FixtureIds,
}

fn author(app: &CellEditor, asset: db::AssetId) -> ProjectAuthorDocument {
    let session = app.project_controller.application_run_source().unwrap().0;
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

fn node(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    template: NodeTemplate,
    property: NodeProperty,
    title: &str,
    position: [f32; 2],
) -> NodeId {
    let id = SystemIdGenerator.generate();
    let mut value = NodeData::new(id, template);
    value.property = property.clone();
    value.title = title.into();
    let appearance = NodePresentation::for_node(&value, position);
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
    data.nodes.push(value);
    data.presentation.nodes.insert(id, appearance);
    if template.has_dynamic_signature() {
        author_signature::configure_node(
            definition,
            graph,
            id,
            property,
            &::blueprint::builtin_operation_specs(),
        )
        .unwrap_or_else(|error| panic!("configure P6 {title}: {error:?}"));
    }
    id
}

fn pin(
    definition: &BlueprintDefinition,
    graph: GraphId,
    node: NodeId,
    name: &str,
) -> BlueprintPinId {
    let value = definition
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.id == node)
        .unwrap();
    (0..value.pin_count())
        .find(|index| value.pin(*index).unwrap().id.as_ref() == name)
        .map(|index| value.pins[index])
        .unwrap_or_else(|| {
            panic!(
                "missing P6 {name} in {} ({:?})",
                value.title, value.template
            )
        })
}

fn wire(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    from: NodeId,
    output: &str,
    to: NodeId,
    input: &str,
) {
    let connection = ConnectionData {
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
        .push(connection);
}

fn host(
    definition: &mut BlueprintDefinition,
    graph: GraphId,
    operation: ::blueprint::HostOperation,
    title: &str,
    position: [f32; 2],
) -> NodeId {
    let template = match operation.kind() {
        ::blueprint::HostOperationKind::Query => NodeTemplate::HostQuery,
        ::blueprint::HostOperationKind::Command => NodeTemplate::HostCommand,
        ::blueprint::HostOperationKind::Task => NodeTemplate::HostTask,
    };
    node(
        definition,
        graph,
        template,
        NodeProperty::HostCall(HostCallProperty {
            operation: Some(operation),
            version: 1,
        }),
        title,
        position,
    )
}

fn resource_binding(
    program: &mut BlueprintProgramDocument,
    asset: db::AssetId,
    name: &str,
) -> BindingId {
    let id = SystemIdGenerator.generate();
    program
        .attachment
        .inline_definition_mut()
        .unwrap()
        .bindings
        .push(BindingDeclaration {
            id,
            name: name.into(),
            kind: BindingKind::Resource,
        });
    // Use the real Program's project resource bindings, not a test Resolver or
    // fabricated frozen resource. The formal importer resolves this reference.
    program.attachment.slot.resources.insert(
        id,
        ProjectDomainAssetReference {
            asset,
            expected_kind: Some(db::AssetKind::Blueprint),
            pinned_revision: None,
        },
    );
    id
}

fn child_program(
    mut program: BlueprintProgramDocument,
    kind: FixtureKind,
    leaf: db::AssetId,
) -> BlueprintProgramDocument {
    let leaf_binding = match kind {
        FixtureKind::Task => Some(resource_binding(
            &mut program,
            leaf,
            "P6 async leaf resource",
        )),
        FixtureKind::Function | FixtureKind::NestedFunction => None,
    };
    let definition = program.attachment.inline_definition_mut().unwrap();
    let graph = SystemIdGenerator.generate();
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: format!("P6 {} body", kind.label()),
        locals: vec![],
        data: Default::default(),
    });
    let export = SystemIdGenerator.generate();
    let argument = SystemIdGenerator.generate();
    let result = SystemIdGenerator.generate();
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "P6 increment".into(),
        kind: kind.interface(),
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Public,
        inputs: vec![PortDeclaration {
            id: argument,
            name: "argument".into(),
            data_type: PinType::Number,
        }],
        outputs: vec![PortDeclaration {
            id: result,
            name: "result".into(),
            data_type: PinType::Number,
        }],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    let (entry, returned, value, value_pin) = match kind {
        FixtureKind::Function | FixtureKind::NestedFunction => {
            // Only the current initializer owns FunctionEntry/Return anchors.
            function_layout::initialize_function(definition, export).unwrap();
            let data = &mut definition
                .graphs
                .iter_mut()
                .find(|g| g.id == graph)
                .unwrap()
                .data;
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
            (entry, returned, entry, argument.to_string())
        }
        FixtureKind::Task => {
            let entry = node(
                definition,
                graph,
                NodeTemplate::BeginPlay,
                NodeProperty::None,
                "P6 async task entry",
                [0., 0.],
            );
            let returned = node(
                definition,
                graph,
                NodeTemplate::Return,
                NodeProperty::Export(Some(export)),
                "P6 async task return",
                [1300., 0.],
            );
            let parameter = node(
                definition,
                graph,
                NodeTemplate::EventParameter,
                NodeProperty::Parameter(Some(argument)),
                "P6 task argument",
                [0., 220.],
            );
            (entry, returned, parameter, "out".into())
        }
    };
    let one = node(
        definition,
        graph,
        NodeTemplate::Float,
        NodeProperty::Float(1.),
        "P6 literal one",
        [220., 320.],
    );
    let add = node(
        definition,
        graph,
        NodeTemplate::Add,
        NodeProperty::None,
        "P6 add one",
        [500., 220.],
    );
    wire(definition, graph, value, &value_pin, add, "a");
    wire(definition, graph, one, "value", add, "b");
    wire(
        definition,
        graph,
        add,
        "result",
        returned,
        &result.to_string(),
    );
    match kind {
        FixtureKind::Function | FixtureKind::NestedFunction => {
            wire(definition, graph, entry, "then", returned, "exec")
        }
        FixtureKind::Task => {
            let delay = node(
                definition,
                graph,
                NodeTemplate::Delay,
                NodeProperty::Duration(WAIT.as_secs_f64()),
                "P6 independent task Delay",
                [220., 0.],
            );
            let resource = node(
                definition,
                graph,
                NodeTemplate::GetBinding,
                NodeProperty::Binding(leaf_binding),
                "P6 frozen leaf resource",
                [500., 400.],
            );
            let create = host(
                definition,
                graph,
                ::blueprint::HostOperation::BlueprintCreate,
                "P6 task HostTask create leaf",
                [500., 0.],
            );
            let start = host(
                definition,
                graph,
                ::blueprint::HostOperation::BlueprintStart,
                "P6 task Host start leaf",
                [900., 0.],
            );
            wire(definition, graph, entry, "then", delay, "exec");
            wire(definition, graph, delay, "completed", create, "exec");
            wire(definition, graph, resource, "out", create, "resource");
            wire(definition, graph, create, "completed", start, "exec");
            wire(definition, graph, create, "instance", start, "instance");
            wire(definition, graph, start, "then", returned, "exec");
        }
    }
    program.validate().unwrap();
    program
}

fn caller_program(
    mut program: BlueprintProgramDocument,
    project: db::ProjectId,
    child: db::AssetId,
    child_definition: &BlueprintDefinition,
    kind: FixtureKind,
) -> BlueprintProgramDocument {
    let binding = resource_binding(&mut program, child, "P6 child resource and public endpoint");
    let main = program.main_graph;
    let definition = program.attachment.inline_definition_mut().unwrap();
    let declaration = child_definition
        .interfaces
        .iter()
        .find(|i| i.kind == kind.interface())
        .unwrap();
    let import = SystemIdGenerator.generate();
    let signature = crate::run_compile::test_support::public_signature(
        child_definition,
        QualifiedInterface {
            project: project.into_raw(),
            owner_asset: child.into_raw(),
            definition: child_definition.id,
            export: declaration.id,
        },
    )
    .unwrap();
    definition.imports.push(InterfaceImport {
        id: import,
        name: "P6 actual imported increment".into(),
        binding,
        signature,
    });
    let entry = definition
        .graph(main)
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.template == NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    let resource = node(
        definition,
        main,
        NodeTemplate::GetBinding,
        NodeProperty::Binding(Some(binding)),
        "P6 frozen child resource",
        [0., 250.],
    );
    let create = host(
        definition,
        main,
        ::blueprint::HostOperation::BlueprintCreate,
        "P6 create child",
        [250., 0.],
    );
    let start = host(
        definition,
        main,
        ::blueprint::HostOperation::BlueprintStart,
        "P6 start child",
        [550., 0.],
    );
    let argument = node(
        definition,
        main,
        NodeTemplate::Float,
        NodeProperty::Float(41.),
        "P6 argument forty one",
        [550., 250.],
    );
    // Release the caller's synchronous segment under ordinary scheduling so
    // the earlier child Ready handler can finish before StopWorld at PublicCall.
    let ready_delay = node(
        definition,
        main,
        NodeTemplate::Delay,
        NodeProperty::Duration(READY_WAIT.as_secs_f64()),
        "P6 dispatch child Ready before public call",
        [750., 0.],
    );
    // Function and Task share the formal author template. The compiler/Runtime
    // select their distinct execution ABI from the actual imported signature.
    let call = node(
        definition,
        main,
        NodeTemplate::PublicCall,
        NodeProperty::PublicInterface(PublicInterfaceProperty {
            import: Some(import),
            event: None,
        }),
        "P6 public call",
        [850., 0.],
    );
    let print = node(
        definition,
        main,
        NodeTemplate::PrintString,
        NodeProperty::for_template(NodeTemplate::PrintString),
        "P6 print result",
        [1150., 0.],
    );
    wire(definition, main, entry, "then", create, "exec");
    wire(definition, main, resource, "out", create, "resource");
    wire(definition, main, create, "completed", start, "exec");
    wire(definition, main, create, "instance", start, "instance");
    wire(definition, main, start, "then", ready_delay, "exec");
    wire(definition, main, ready_delay, "completed", call, "exec");
    wire(definition, main, create, "instance", call, "target");
    wire(
        definition,
        main,
        argument,
        "value",
        call,
        &declaration.inputs[0].id.to_string(),
    );
    wire(definition, main, call, "completed", print, "exec");
    wire(
        definition,
        main,
        call,
        &declaration.outputs[0].id.to_string(),
        print,
        "value",
    );
    program.validate().unwrap();
    program
}

fn nested_function_program(
    mut program: BlueprintProgramDocument,
    project: db::ProjectId,
    leaf: db::AssetId,
    leaf_definition: &BlueprintDefinition,
) -> BlueprintProgramDocument {
    let binding = resource_binding(&mut program, leaf, "P6 nested actual leaf endpoint");
    let main = program.main_graph;
    let definition = program.attachment.inline_definition_mut().unwrap();
    let variable = SystemIdGenerator.generate();
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "P6 live leaf instance".into(),
        data_type: PinType::Handle,
        default: AuthorValue::None,
    });
    let exported = definition
        .interfaces
        .iter()
        .find(|item| item.kind == InterfaceKind::Function)
        .unwrap()
        .clone();
    let leaf_export = leaf_definition
        .interfaces
        .iter()
        .find(|item| item.kind == InterfaceKind::Function)
        .unwrap();
    let import = SystemIdGenerator.generate();
    definition.imports.push(InterfaceImport {
        id: import,
        name: "P6 nested leaf Function".into(),
        binding,
        signature: crate::run_compile::test_support::public_signature(
            leaf_definition,
            QualifiedInterface {
                project: project.into_raw(),
                owner_asset: leaf.into_raw(),
                definition: leaf_definition.id,
                export: leaf_export.id,
            },
        )
        .unwrap(),
    });
    // Target creation belongs only to the ordinary Ready handler, never to a
    // synchronous Function. Its handle is retained in the actual child instance.
    let ready = definition
        .graph(main)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    let resource = node(
        definition,
        main,
        NodeTemplate::GetBinding,
        NodeProperty::Binding(Some(binding)),
        "P6 nested leaf resource",
        [0., 240.],
    );
    let create = host(
        definition,
        main,
        ::blueprint::HostOperation::BlueprintCreate,
        "P6 Ready create nested leaf",
        [250., 0.],
    );
    let store = node(
        definition,
        main,
        NodeTemplate::SetVariable,
        NodeProperty::Variable(Some(variable)),
        "P6 Ready retain actual leaf",
        [550., 0.],
    );
    let start = host(
        definition,
        main,
        ::blueprint::HostOperation::BlueprintStart,
        "P6 Ready start nested leaf",
        [850., 0.],
    );
    wire(definition, main, ready, "then", create, "exec");
    wire(definition, main, resource, "out", create, "resource");
    wire(definition, main, create, "completed", store, "exec");
    wire(definition, main, create, "instance", store, "value");
    wire(definition, main, store, "then", start, "exec");
    wire(definition, main, create, "instance", start, "instance");
    let graph = exported.graph.unwrap();
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|owner| owner.id == graph)
        .unwrap()
        .data;
    let entry = data
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::FunctionEntry)
        .unwrap()
        .id;
    let returned = data
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::Return)
        .unwrap()
        .id;
    data.nodes
        .retain(|node| node.id == entry || node.id == returned);
    data.presentation
        .nodes
        .retain(|id, _| *id == entry || *id == returned);
    data.connections.clear();
    let target = node(
        definition,
        graph,
        NodeTemplate::GetVariable,
        NodeProperty::Variable(Some(variable)),
        "P6 nested actual target",
        [0., 240.],
    );
    let call = node(
        definition,
        graph,
        NodeTemplate::PublicCall,
        NodeProperty::PublicInterface(PublicInterfaceProperty {
            import: Some(import),
            event: None,
        }),
        "P6 nested public Function call",
        [350., 0.],
    );
    wire(definition, graph, entry, "then", call, "exec");
    wire(definition, graph, target, "out", call, "target");
    wire(
        definition,
        graph,
        entry,
        &exported.inputs[0].id.to_string(),
        call,
        &leaf_export.inputs[0].id.to_string(),
    );
    wire(definition, graph, call, "completed", returned, "exec");
    wire(
        definition,
        graph,
        call,
        &leaf_export.outputs[0].id.to_string(),
        returned,
        &exported.outputs[0].id.to_string(),
    );
    program.validate().unwrap();
    program
}

fn import(app: &mut CellEditor, name: &str, program: &BlueprintProgramDocument) -> db::AssetId {
    let session = app.project_controller.application_run_source().unwrap().0;
    let project = session.current_explorer_snapshot().unwrap().project_id;
    let before = app.project_controller.document_catalog().unwrap();
    let outcome = app.project_controller.handle(
        "project",
        ProjectExplorerAction::ImportFiles {
            destination_key: project.to_string(),
            files: vec![eui_components::ProjectExplorerImportFile {
                name: name.into(),
                bytes: encode_program(program).unwrap(),
            }],
        },
    );
    settle(app, Some(outcome));
    let asset = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(id, _, _)| !before.iter().any(|(old, _, _)| id == old))
        .unwrap()
        .0;
    let outcome = app.project_controller.save_project();
    settle(app, Some(outcome));
    asset
}

fn fixture(kind: FixtureKind) -> Fixture {
    std::fs::create_dir_all(ARTIFACT_ROOT).unwrap();
    let directory = tempfile::Builder::new()
        .prefix(&format!("{}-", kind.label()))
        .tempdir_in(ARTIFACT_ROOT)
        .unwrap();
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_user_state_root_for_test(directory.path().join("user-state"));
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            directory
                .path()
                .join(format!("p6-{}.cell", kind.label()))
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    let seed = create_asset(&mut app, ProjectAssetTemplate::Blueprint);
    open(&mut app, seed);
    let seed_author = author(&app, seed);
    let leaf_program = if matches!(kind, FixtureKind::NestedFunction) {
        child_program(
            decode_program(&seed_author.document.bytes).unwrap(),
            FixtureKind::Function,
            seed,
        )
    } else {
        decode_program(&seed_author.document.bytes).unwrap()
    };
    let leaf = import(&mut app, "P6Leaf.bp", &leaf_program);
    let mut candidate = child_program(
        decode_program(&seed_author.document.bytes).unwrap(),
        kind,
        leaf,
    );
    if matches!(kind, FixtureKind::NestedFunction) {
        let leaf_author = author(&app, leaf);
        let imported_leaf = decode_program(&leaf_author.document.bytes).unwrap();
        candidate = nested_function_program(
            candidate,
            seed_author.project,
            leaf,
            imported_leaf.attachment.inline_definition().unwrap(),
        );
    }
    let child = import(&mut app, "P6Child.bp", &candidate);
    // Relation validation sees the published, imported authority, including any
    // rewritten persistent IDs. Do not sign imports using the pre-import candidate.
    let child_author = author(&app, child);
    let imported_child = decode_program(&child_author.document.bytes).unwrap();
    let caller = import(
        &mut app,
        "P6Caller.bp",
        &caller_program(
            decode_program(&seed_author.document.bytes).unwrap(),
            seed_author.project,
            child,
            imported_child.attachment.inline_definition().unwrap(),
            kind,
        ),
    );
    open(&mut app, caller);
    let outcome = app
        .project_controller
        .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: caller.to_string(),
        }]);
    settle(&mut app, Some(outcome));
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let caller_author = author(&app, caller);
    let imported_caller = decode_program(&caller_author.document.bytes).unwrap();
    let caller_def = imported_caller.attachment.inline_definition().unwrap();
    let child_def = imported_child.attachment.inline_definition().unwrap();
    let body = child_def
        .interfaces
        .iter()
        .find(|i| i.kind == kind.interface())
        .unwrap()
        .graph
        .unwrap();
    let named = |definition: &BlueprintDefinition, graph, title: &str| {
        definition
            .graph(graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| n.title == title)
            .unwrap()
            .id
    };
    let ids = FixtureIds {
        ready_owners: if matches!(kind, FixtureKind::NestedFunction) {
            3
        } else {
            2
        },
        project: caller_author.project,
        caller,
        child,
        leaf,
        caller_definition: caller_def.id,
        child_definition: child_def.id,
        main: imported_caller.main_graph,
        body,
        call: named(caller_def, imported_caller.main_graph, "P6 public call"),
        print: named(caller_def, imported_caller.main_graph, "P6 print result"),
        body_stop: named(
            child_def,
            body,
            match kind {
                FixtureKind::Function => "P6 add one",
                FixtureKind::Task => "P6 independent task Delay",
                FixtureKind::NestedFunction => "P6 nested public Function call",
            },
        ),
        host_create: match kind {
            FixtureKind::Function | FixtureKind::NestedFunction => None,
            FixtureKind::Task => Some(named(child_def, body, "P6 task HostTask create leaf")),
        },
    };
    ready_configuration(&mut app);
    Fixture {
        directory,
        app,
        ids,
    }
}

fn ready_configuration(app: &mut CellEditor) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(outcome) = app.project_controller.poll_async() {
            assert!(outcome.error_code.is_none(), "{outcome:?}");
            app.apply_project_outcome(outcome);
        }
        if app.project_controller.breakpoint_configuration().is_ok() {
            return;
        }
        assert!(Instant::now() < deadline, "P6 configuration did not load");
        std::thread::yield_now();
    }
}

fn breakpoint(
    app: &mut CellEditor,
    ids: &FixtureIds,
    asset: db::AssetId,
    graph: GraphId,
    node: NodeId,
) {
    let definition = if asset == ids.caller {
        ids.caller_definition
    } else {
        ids.child_definition
    };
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
                    asset,
                    definition,
                    graph,
                    node,
                },
                enabled: true,
            },
        )
        .unwrap();
}

fn start(app: &mut CellEditor, ids: &FixtureIds) {
    app.start_application_run().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.application_run_ui.preparing.is_some() || app.application_run_ui.tasks.is_pending() {
        EuiApplication::service_host_work(app);
        assert!(
            Instant::now() < deadline,
            "P6 prepare: {}",
            app.application_run_ui.status
        );
        std::thread::yield_now();
    }
    app.authorize_debug_access(DebugAccess::Control).unwrap();
    let shared = app.application_run_ui.shared.borrow();
    let run = &shared
        .as_ref()
        .expect("actual ApplicationRun must install")
        .run;
    let input = run.prepared_input();
    assert_eq!(input.frozen.root.asset, ids.caller);
    for asset in [ids.caller, ids.child] {
        let key = input.frozen.floating[&asset];
        let compiled = &input.programs[&key];
        let source = compiled.definition_source.unwrap();
        assert_eq!(
            source.resource,
            crate::run_compile::frozen_reference(&input.frozen, asset, key.pinned,).unwrap()
        );
        assert_eq!(source.resource.resource, asset.into_raw());
        assert_eq!(source.resource.project, ids.project.into_raw());
        let actual = author(app, asset);
        assert_eq!(
            input.frozen.assets[&key].bytes.as_slice(),
            &actual.document.bytes[..]
        );
    }
    assert_eq!(run.observe().active_time, Duration::ZERO);
    assert!(run.observe().tasks > 0);
}

fn tick(app: &mut CellEditor, delta: Duration) {
    let mut shared = app.application_run_ui.shared.borrow_mut();
    let live = shared.as_mut().unwrap();
    live.run.tick(delta, &mut live.host).unwrap();
    live.host.pump(live.run.session_mut()).unwrap();
    assert_eq!(
        live.run.observe().faulted_instances,
        0,
        "{:?}",
        live.run.observe()
    );
}

fn paused(app: &CellEditor) -> DebugTaskLease {
    let shared = app.application_run_ui.shared.borrow();
    shared
        .as_ref()
        .unwrap()
        .run
        .session()
        .debug_selection()
        .unwrap()
}

fn finish_child_ready_before_call(app: &mut CellEditor, ids: &FixtureIds) {
    for _ in 0..128 {
        tick(app, Duration::ZERO);
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        let observation = live.run.observe();
        let session = live.run.session();
        let targets = session.debug_targets(session.limits().tasks).unwrap();
        let child_tasks = targets
            .iter()
            .filter(|target| {
                target
                    .code_source
                    .is_some_and(|source| source.resource.resource == ids.child.into_raw())
            })
            .collect::<Vec<_>>();
        if observation.owners == ids.ready_owners
            && child_tasks.is_empty()
            && observation.tasks == 1
            && observation.waiting == 1
            && observation.ready_items == 0
            && observation.queued_events == 0
            && live.host.pending_len() == 0
        {
            assert_eq!(observation.owners, ids.ready_owners);
            assert!(
                child_tasks.is_empty(),
                "earlier child Ready tasks remain: {child_tasks:?}"
            );
            assert_eq!(observation.tasks, 1);
            assert_eq!(observation.ready_items, 0);
            assert_eq!(observation.queued_events, 0);
            assert_eq!(live.host.pending_len(), 0);
            assert_eq!(targets.len(), 1);
            assert_eq!(targets[0].scope.instance, live.run.root_instance().unwrap());
            assert!(matches!(
                targets[0].state,
                cell_runtime::DebugTargetState::Waiting
            ));
            assert!(session.observe_public_calls().is_empty());
            assert_eq!(observation.active_time, Duration::ZERO);
            eprintln!(
                "P6_CHILD_READY_FINISHED observation={observation:?} root_wait={:?} child_tasks={child_tasks:?}",
                targets[0]
            );
            drop(shared);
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
            tick(app, READY_WAIT);
            return;
        }
    }
    panic!("ordinary FIFO did not finish child Ready before PublicCall");
}

fn pause_at_call(app: &mut CellEditor, ids: &FixtureIds) -> DebugTaskLease {
    breakpoint(app, ids, ids.caller, ids.main, ids.call);
    start(app, ids);
    finish_child_ready_before_call(app, ids);
    for _ in 0..128 {
        tick(app, Duration::ZERO);
        let shared = app.application_run_ui.shared.borrow();
        let run = &shared.as_ref().unwrap().run;
        if run.observe().state == RunState::Paused {
            let lease = run.session().debug_selection().unwrap();
            let snapshot = run
                .session()
                .debug_frames(&lease, DebugSnapshotLimits::default())
                .unwrap();
            assert_eq!(snapshot.pause.cursor.source.graph, ids.main);
            assert_eq!(snapshot.pause.cursor.source.node, Some(ids.call));
            let targets = run
                .session()
                .debug_targets(run.session().limits().tasks)
                .unwrap();
            assert!(
                targets.iter().all(|target| !target
                    .code_source
                    .is_some_and(|source| source.resource.resource == ids.child.into_raw())),
                "StopWorld must not be asked to advance an earlier child Ready handler: {targets:?}"
            );
            drop(shared);
            app.poll_runtime_debugger();
            app.open_runtime_debugger().unwrap();
            return lease;
        }
    }
    panic!("P6 caller did not reach PublicCall breakpoint");
}

fn advance(app: &mut CellEditor, command: DebugCommand) {
    app.authorize_debug_access(DebugAccess::Control).unwrap();
    let button = match command {
        DebugCommand::StepInto => "debug-into",
        DebugCommand::StepOver => "debug-over",
        DebugCommand::StepOut => "debug-out",
        DebugCommand::Continue => "debug-continue",
        _ => panic!("P6 fixture only uses formal GUI stepping/continue"),
    };
    let source = app
        .debugger_ui
        .template_output_mut()
        .unwrap()
        .id(button)
        .unwrap();
    assert!(app.handle_debugger_action(&eui::UiAction::new(source, eui::UiActionKind::Activated)));
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut reported_wait = false;
    loop {
        app.poll_runtime_debugger();
        let shared = app.application_run_ui.shared.borrow();
        let selection = shared.as_ref().unwrap().run.session().debug_selection();
        if !reported_wait
            && selection
                .as_ref()
                .is_some_and(|lease| lease.core_pause_generation.is_none())
        {
            let session = shared.as_ref().unwrap().run.session();
            let targets = session.debug_targets(session.limits().tasks).unwrap();
            let calls = session.observe_public_calls();
            for call in &calls {
                let same_owner = targets
                    .iter()
                    .filter(|target| target.scope.owner == call.target.owner)
                    .collect::<Vec<_>>();
                eprintln!("P6_WAIT_PUBLIC_CALL call={call:?} target_owner_tasks={same_owner:?}");
            }
            eprintln!(
                "P6_WAIT_DIRECTORY observation={:?} selection={selection:?} targets={targets:?}",
                session.observe()
            );
            reported_wait = true;
        }
        if selection
            .as_ref()
            .is_none_or(|lease| lease.core_pause_generation.is_some())
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "P6 real GUI cross-call step stalled: {} / {:?}",
            app.debugger_ui.status,
            selection
        );
        std::thread::yield_now();
    }
}

fn complete_and_assert_42(app: &mut CellEditor, ids: &FixtureIds) {
    let time = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .observe()
        .active_time;
    if time == Duration::ZERO {
        finish_child_ready_before_call(app, ids);
    }
    for attempt in 0..128 {
        if app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe()
            .state
            == RunState::Completed
        {
            break;
        }
        tick(app, Duration::ZERO);
        let shared = app.application_run_ui.shared.borrow();
        let run = &shared.as_ref().unwrap().run;
        if run.observe().state == RunState::Completed {
            break;
        }
        assert!(attempt < 127, "P6 completion stalled: {:?}", run.observe());
    }
    let mut shared = app.application_run_ui.shared.borrow_mut();
    let live = shared.as_mut().unwrap();
    let outputs = live.host.take_outputs();
    assert!(
        live.run.observe().diagnostics.is_empty(),
        "P6 runtime diagnostics before output: {:?}",
        live.run.observe()
    );
    assert_eq!(
        outputs.len(),
        2,
        "one Print effect, two channels: {outputs:?}"
    );
    let screen = outputs
        .iter()
        .find(|o| o.message.channel == RuntimeMessageChannel::Screen)
        .unwrap();
    let console = outputs
        .iter()
        .find(|o| o.message.channel == RuntimeMessageChannel::Console)
        .unwrap();
    assert_eq!(screen.message.text, "42");
    assert_eq!(screen.message.text, console.message.text);
    assert_eq!(screen.message.scope, console.message.scope);
    assert_eq!(screen.message.call, console.message.call);
    assert_eq!(screen.message.source, console.message.source);
    assert_eq!(screen.message.source.owner.resource, ids.caller.into_raw());
    assert_eq!(screen.message.source.node, Some(ids.print));
    assert!(live.run.session().observe_public_calls().is_empty());
}

fn documents(app: &CellEditor, ids: &FixtureIds) -> Vec<ProjectAuthorDocument> {
    [ids.caller, ids.child, ids.leaf]
        .into_iter()
        .map(|asset| author(app, asset))
        .collect()
}

fn history_readonly_observation(
    app: &CellEditor,
    history: &cell_runtime::DebugHistoryLease,
) -> (Vec<ProjectAuthorDocument>, String) {
    let authors = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .map(|(asset, _, _)| author(app, asset))
        .collect();
    let shared = app.application_run_ui.shared.borrow();
    let run = &shared.as_ref().unwrap().run;
    let session = run.session();
    let live_trace = session
        .debug_selection()
        .map(|lease| session.debug_trace(&lease, 128, 32 * 1024));
    // Preserve a real disabled/not-captured trace result too; never manufacture
    // trace events or enable recording as a side effect of inspecting history.
    let observation = format!(
        "run={:?}; targets={:?}; selection={:?}; owners={:?}; requests={:?}; history={:?}; terminal_trace={:?}; live_trace={:?}; author_history={:?}",
        run.observe(),
        session.debug_targets(session.limits().tasks.min(1024)),
        session.debug_selection(),
        session.observe_owners(),
        session.observe_public_calls(),
        session.debug_history(32),
        session.debug_history_trace(history, 128, 32 * 1024),
        live_trace,
        app.project_controller.history_state_for_test(),
    );
    (authors, observation)
}

fn select_history_through_gui(
    app: &mut CellEditor,
    scope: ::blueprint::InvocationScope,
    expected: &str,
) {
    app.open_runtime_debugger().unwrap();
    let entries = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .session()
        .debug_history(32)
        .unwrap();
    let index = entries
        .iter()
        .position(|entry| entry.lease.scope == scope)
        .unwrap();
    let exact = entries[index].lease;
    let live_status = app.debugger_ui.status.clone();
    let live_lease = app.debugger_ui.lease.clone();
    let before = history_readonly_observation(app, &exact);
    {
        let shared = app.application_run_ui.shared.borrow();
        let session = shared.as_ref().unwrap().run.session();
        assert_eq!(live_lease, session.debug_selection());
        let targets = session
            .debug_targets(session.limits().tasks.min(1024))
            .unwrap();
        if let Some(lease) = &live_lease {
            assert!(
                targets.iter().any(|target| target.scope == lease.scope),
                "live selection must identify an actual runtime task"
            );
        } else {
            assert_eq!(
                live_status,
                if targets.is_empty() {
                    "当前没有活动调试调用。"
                } else {
                    "请选择一个调试调用。"
                }
            );
        }
    }
    let source = app
        .debugger_ui
        .template_output_mut()
        .unwrap()
        .id("debug-history-list")
        .unwrap();
    let action = eui::UiAction::new(source, eui::UiActionKind::SelectionChanged).with_value(
        eui::UiActionValue::Selection {
            index,
            key: Some(eui::UiSelectionKey::Text(index.to_string())),
        },
    );
    assert!(app.handle_debugger_action(&action));
    let selected = app.debug_inspection_model();
    assert_eq!(selected.selected_history, Some(index));
    assert!(
        !selected.can_select_caller,
        "terminal relations are immutable, not live task aliases"
    );
    assert_eq!(
        app.debugger_ui.status, expected,
        "the actual selected history lease {exact:?} must own the top status, not a live target"
    );
    let source = app
        .debugger_ui
        .template_output_mut()
        .unwrap()
        .id("debug-inspect-live")
        .unwrap();
    assert!(app.handle_debugger_action(&eui::UiAction::new(source, eui::UiActionKind::Activated)));
    // Check immediate delivery, without an extra frame/refresh or runtime tick.
    assert_eq!(
        app.debugger_ui.status, live_status,
        "InspectLive must restore the real live scope/prompt, not a terminal title"
    );
    assert!(!app.debugger_ui.status.starts_with("保留现场："));
    assert_eq!(
        app.debugger_ui.lease, live_lease,
        "InspectLive is not a control-target switch or a history task alias"
    );
    assert_eq!(app.debug_inspection_model().selected_history, None);
    assert_eq!(
        history_readonly_observation(app, &exact),
        before,
        "SelectHistory/InspectLive must not advance VM time, trace, queue, requests or author state"
    );
}

struct LocalFunction {
    graph: GraphId,
    export: ExportId,
    entry: NodeId,
    returned: NodeId,
    argument: PortId,
    result: PortId,
}
fn local_function(definition: &mut BlueprintDefinition, name: &str) -> LocalFunction {
    let graph = SystemIdGenerator.generate();
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: name.into(),
        locals: vec![],
        data: Default::default(),
    });
    let export = SystemIdGenerator.generate();
    let argument = SystemIdGenerator.generate();
    let result = SystemIdGenerator.generate();
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: name.into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![PortDeclaration {
            id: argument,
            name: "argument".into(),
            data_type: PinType::Number,
        }],
        outputs: vec![PortDeclaration {
            id: result,
            name: "result".into(),
            data_type: PinType::Number,
        }],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    function_layout::initialize_function(definition, export).unwrap();
    let data = &mut definition
        .graphs
        .iter_mut()
        .find(|g| g.id == graph)
        .unwrap()
        .data;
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
    LocalFunction {
        graph,
        export,
        entry,
        returned,
        argument,
        result,
    }
}

struct UiFixture {
    directory: tempfile::TempDir,
    app: CellEditor,
    asset: db::AssetId,
}

fn import_bytes(app: &mut CellEditor, name: &str, bytes: Vec<u8>) -> db::AssetId {
    let project = app.project_controller.current_project_id().unwrap();
    let before = app.project_controller.document_catalog().unwrap();
    let outcome = app.project_controller.handle(
        "project",
        ProjectExplorerAction::ImportFiles {
            destination_key: project.to_string(),
            files: vec![eui_components::ProjectExplorerImportFile {
                name: name.into(),
                bytes,
            }],
        },
    );
    settle(app, Some(outcome));
    let asset = app
        .project_controller
        .document_catalog()
        .unwrap()
        .into_iter()
        .find(|(id, _, _)| !before.iter().any(|(old, _, _)| id == old))
        .unwrap()
        .0;
    let outcome = app.project_controller.save_project();
    settle(app, Some(outcome));
    asset
}

fn replace_current_ui_author(app: &mut CellEditor, asset: db::AssetId, bytes: Vec<u8>) {
    let (session, revision, generation) = app.project_controller.application_run_source().unwrap();
    let project = app.project_controller.current_project_id().unwrap();
    let command = cell_project::ProjectCommand::ReplaceAssetContent {
        asset,
        role: "content".into(),
        bytes,
    };
    #[cfg(feature = "memory-authoring-test")]
    if let Some(cursor) = session.author_cursor().unwrap() {
        let plan = pollster::block_on(session.prepare_session_edit(
            SystemIdGenerator.generate(),
            command,
            "P6 current UI author fixture".into(),
            revision,
            cursor,
        ))
        .unwrap();
        let receipt = pollster::block_on(session.apply_prepared_session_edit(plan)).unwrap();
        assert_eq!(
            receipt.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession,
            "{receipt:?}"
        );
        let outcome = app
            .project_controller
            .consume_automation_session_result(project, generation, session, receipt);
        settle(app, Some(outcome));
        return;
    }
    let receipt = pollster::block_on(session.execute_command_at_revision(
        command,
        "P6 current UI author fixture".into(),
        revision,
    ))
    .unwrap();
    assert_eq!(
        receipt.status,
        cell_project::ProjectCommandStatus::Applied,
        "{receipt:?}"
    );
    let outcome = app
        .project_controller
        .consume_automation_result_from_source(project, generation, session, receipt);
    settle(app, Some(outcome));
}

struct SharedFixture {
    directory: tempfile::TempDir,
    app: CellEditor,
    host: db::AssetId,
    library: db::AssetId,
    graph: GraphId,
    definition: DefinitionId,
    print: NodeId,
}

fn lifecycle_attachment(
    ready: &str,
    closed: &str,
    target: cell_3d::document::SceneEntityId,
    prefix: &str,
) -> cell_3d::document::SceneBehaviorAttachment {
    let mut definition = BlueprintDefinition::new(SystemIdGenerator.generate());
    let binding = SystemIdGenerator.generate();
    definition.bindings.push(BindingDeclaration {
        id: binding,
        name: "P6 real local entity".into(),
        kind: BindingKind::LocalTarget,
    });
    let variable = SystemIdGenerator.generate();
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "P6 observed live translation".into(),
        data_type: PinType::Vector,
        default: AuthorValue::Vector([0., 0., 0.]),
    });
    for (event_name, marker) in [
        (ready, format!("{prefix}_READY")),
        (closed, format!("{prefix}_CLOSED")),
    ] {
        let graph = if let Some(graph) = definition.main_event_graph {
            graph
        } else {
            let graph = SystemIdGenerator.generate();
            definition.graphs.push(GraphDefinition {
                id: graph,
                name: "P6 owner lifecycle events".into(),
                locals: vec![],
                data: Default::default(),
            });
            definition.main_event_graph = Some(graph);
            graph
        };
        let entry = node(
            &mut definition,
            graph,
            NodeTemplate::BeginPlay,
            NodeProperty::None,
            event_name,
            [0., 0.],
        );
        let event = SystemIdGenerator.generate();
        definition.events.push(EventDeclaration {
            id: event,
            name: event_name.into(),
            parameters: vec![],
            host_event: Some(event_name.into()),
            entry: Some(entry),
        });
        definition.handlers.push(EventHandlerDeclaration {
            id: SystemIdGenerator.generate(),
            event,
            graph,
            entry,
            target: None,
            host_event: event_name.into(),
        });
        let print = node(
            &mut definition,
            graph,
            NodeTemplate::PrintString,
            NodeProperty::PrintString(PrintStringProperty {
                text: marker,
                ..Default::default()
            }),
            "P6 lifecycle output",
            [1050., 0.],
        );
        if event_name == ready {
            let local = node(
                &mut definition,
                graph,
                NodeTemplate::GetBinding,
                NodeProperty::Binding(Some(binding)),
                "P6 local target",
                [0., 240.],
            );
            let position = node(
                &mut definition,
                graph,
                NodeTemplate::Vector,
                NodeProperty::Vector([3., 2., 1.]),
                "P6 live position",
                [0., 380.],
            );
            let rotation = node(
                &mut definition,
                graph,
                NodeTemplate::Vector,
                NodeProperty::Vector([0., 0., 0.]),
                "P6 live rotation",
                [0., 500.],
            );
            let scale = node(
                &mut definition,
                graph,
                NodeTemplate::Vector,
                NodeProperty::Vector([1., 1., 1.]),
                "P6 live scale",
                [0., 620.],
            );
            let set = host(
                &mut definition,
                graph,
                ::blueprint::HostOperation::SceneSetTransform,
                "P6 actual Host transform",
                [300., 0.],
            );
            let query = host(
                &mut definition,
                graph,
                ::blueprint::HostOperation::SceneGetTransform,
                "P6 actual Host query",
                [300., 320.],
            );
            let retain = node(
                &mut definition,
                graph,
                NodeTemplate::SetVariable,
                NodeProperty::Variable(Some(variable)),
                "P6 retain actual query",
                [700., 0.],
            );
            wire(&mut definition, graph, entry, "then", set, "exec");
            wire(&mut definition, graph, local, "out", set, "target");
            wire(
                &mut definition,
                graph,
                position,
                "value",
                set,
                "translation",
            );
            wire(
                &mut definition,
                graph,
                rotation,
                "value",
                set,
                "rotation_euler_degrees",
            );
            wire(&mut definition, graph, scale, "value", set, "scale");
            wire(&mut definition, graph, local, "out", query, "target");
            wire(
                &mut definition,
                graph,
                query,
                "translation",
                retain,
                "value",
            );
            wire(&mut definition, graph, set, "then", retain, "exec");
            wire(&mut definition, graph, retain, "then", print, "exec");
        } else {
            wire(&mut definition, graph, entry, "then", print, "exec");
        }
    }
    definition.validate(Default::default()).unwrap();
    BehaviorAttachment::from_inline(
        SystemIdGenerator.generate(),
        EmbeddedBehavior {
            definition,
            slot: BehaviorSlot {
                targets: std::collections::BTreeMap::from([(
                    binding,
                    cell_3d::document::SceneBehaviorTarget::Entity { entity: target },
                )]),
                ..Default::default()
            },
        },
    )
}

struct SceneFixture {
    directory: tempfile::TempDir,
    app: CellEditor,
    scene: db::AssetId,
    prefab: db::AssetId,
}
fn scene_lifecycle_fixture() -> SceneFixture {
    let Fixture {
        directory, mut app, ..
    } = fixture(FixtureKind::Function);
    let seed = create_asset(&mut app, ProjectAssetTemplate::Prefab);
    let prefab_adapter = scene_editor::PrefabProjectAdapter::new();
    let mut prefab = prefab_adapter
        .decode(&author(&app, seed).document.bytes)
        .unwrap();
    prefab.scene.name = "P6 lifecycle Prefab".into();
    prefab.scene.attachment = Some(lifecycle_attachment(
        "prefab.ready",
        "prefab.closed",
        prefab.root,
        "P6_PREFAB",
    ));
    let prefab_asset = import_bytes(
        &mut app,
        "P6Lifecycle.prefab",
        prefab_adapter.encode(&prefab).unwrap(),
    );
    let mut scene = cell_3d::document::SceneDocument::new("P6 Scene with real Prefab lifecycle");
    let camera_entity = scene
        .create_entity(&mut SystemIdGenerator, None, "P6 explicit main camera")
        .unwrap();
    let camera = scene
        .add_component(
            &mut SystemIdGenerator,
            camera_entity,
            cell_3d::document::SceneCamera::perspective_default().into_component(),
        )
        .unwrap();
    scene.set_main_camera(Some(camera)).unwrap();
    let entity = scene
        .create_entity(&mut SystemIdGenerator, None, "P6 live Host entity")
        .unwrap();
    scene
        .instantiate_prefab(
            &mut SystemIdGenerator,
            None,
            prefab_asset,
            "P6 actual Prefab instance",
        )
        .unwrap();
    scene.attachment = Some(lifecycle_attachment(
        "scene.ready",
        "scene.closed",
        entity,
        "P6_SCENE",
    ));
    let scene_asset = import_bytes(
        &mut app,
        "P6Lifecycle.scene",
        scene_editor::SceneProjectAdapter::new()
            .encode(&scene)
            .unwrap(),
    );
    let outcome = app
        .project_controller
        .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: scene_asset.to_string(),
        }]);
    settle(&mut app, Some(outcome));
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    SceneFixture {
        directory,
        app,
        scene: scene_asset,
        prefab: prefab_asset,
    }
}

#[test]
fn p6_scene_prefab_ready_host_transform_closed_and_stop_leave_author_bytes_unchanged() {
    let SceneFixture {
        directory: _directory,
        mut app,
        scene,
        prefab,
    } = scene_lifecycle_fixture();
    let before = [author(&app, scene), author(&app, prefab)];
    let history = app.project_controller.history_state_for_test();
    prepare_main(&mut app);
    for _ in 0..64 {
        tick(&mut app, Duration::ZERO);
    }
    let messages = app
        .application_run_ui
        .shared
        .borrow_mut()
        .as_mut()
        .unwrap()
        .host
        .take_outputs();
    for marker in ["P6_SCENE_READY", "P6_PREFAB_READY"] {
        assert_eq!(
            messages
                .iter()
                .filter(|message| message.message.text == marker)
                .count(),
            2,
            "{messages:?}"
        );
    }
    {
        let shared = app.application_run_ui.shared.borrow();
        let run = &shared.as_ref().unwrap().run;
        assert!(run.observe().diagnostics.is_empty(), "{:?}", run.observe());
        for asset in [scene, prefab] {
            let key = run.prepared_input().frozen.floating[&asset];
            let program = &run.prepared_input().programs[&key];
            let variable = program
                .variables
                .iter()
                .find(|(_, (ty, _))| *ty == ::blueprint::ValueType::Vector)
                .unwrap()
                .0;
            let instance = run
                .session()
                .observe_owners()
                .into_iter()
                .flat_map(|owner| owner.instances)
                .find(|instance| {
                    run.session()
                        .debug_code_source(*instance)
                        .ok()
                        .flatten()
                        .is_some_and(|source| source.resource.resource == asset.into_raw())
                })
                .unwrap();
            assert_eq!(
                run.session().variable(instance, *variable).unwrap(),
                ::blueprint::Value::Vector([3., 2., 1.])
            );
        }
    }
    app.stop_application_run();
    for marker in ["P6_SCENE_CLOSED", "P6_PREFAB_CLOSED"] {
        assert_eq!(
            app.run_output
                .entries()
                .iter()
                .filter(|record| record.text == marker)
                .count(),
            1
        );
    }
    assert!(app.application_run_ui.shared.borrow().is_none());
    assert_eq!([author(&app, scene), author(&app, prefab)], before);
    assert_eq!(app.project_controller.history_state_for_test(), history);
}
fn shared_fixture() -> SharedFixture {
    let Fixture {
        directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Function);
    let mut candidate = decode_program(&author(&app, ids.leaf).document.bytes).unwrap();
    let graph = candidate.main_graph;
    let definition = candidate.attachment.inline_definition_mut().unwrap();
    let inner = local_function(definition, "P6 Shared Increment");
    let one = node(
        definition,
        inner.graph,
        NodeTemplate::Float,
        NodeProperty::Float(1.),
        "P6 Shared one",
        [0., 240.],
    );
    let add = node(
        definition,
        inner.graph,
        NodeTemplate::Add,
        NodeProperty::None,
        "P6 Shared add",
        [250., 200.],
    );
    wire(
        definition,
        inner.graph,
        inner.entry,
        &inner.argument.to_string(),
        add,
        "a",
    );
    wire(definition, inner.graph, one, "value", add, "b");
    wire(
        definition,
        inner.graph,
        add,
        "result",
        inner.returned,
        &inner.result.to_string(),
    );
    wire(
        definition,
        inner.graph,
        inner.entry,
        "then",
        inner.returned,
        "exec",
    );
    let entry = definition
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.template == NodeTemplate::BeginPlay)
        .unwrap()
        .id;
    let argument = node(
        definition,
        graph,
        NodeTemplate::Float,
        NodeProperty::Float(41.),
        "P6 Shared argument",
        [0., 240.],
    );
    let call = node(
        definition,
        graph,
        NodeTemplate::CallFunction,
        NodeProperty::Export(Some(inner.export)),
        "P6 Shared actual call",
        [250., 0.],
    );
    let print = node(
        definition,
        graph,
        NodeTemplate::PrintString,
        NodeProperty::for_template(NodeTemplate::PrintString),
        "P6 Shared print 42",
        [550., 0.],
    );
    wire(definition, graph, entry, "then", call, "exec");
    wire(
        definition,
        graph,
        argument,
        "value",
        call,
        &inner.argument.to_string(),
    );
    wire(definition, graph, call, "then", print, "exec");
    wire(
        definition,
        graph,
        call,
        &inner.result.to_string(),
        print,
        "value",
    );
    let library_document = BlueprintLibraryDocument::new(
        definition.clone(),
        LibraryRequirements::<ProjectDomainAssetReference> {
            host_kind: LibraryHostKind::Blueprint,
            bindings: Default::default(),
        },
    );
    let library = import_bytes(
        &mut app,
        "P6SharedCode.blueprint_library",
        library_document::encode_library(&library_document).unwrap(),
    );
    let imported = library_document::decode_library(&author(&app, library).document.bytes).unwrap();
    open(&mut app, library);
    let host_document = BlueprintProgramDocument::new(
        BehaviorAttachment {
            slot_id: SystemIdGenerator.generate(),
            source: BehaviorSource::Shared {
                resource: ProjectDomainAssetReference {
                    asset: library,
                    expected_kind: Some(library_document::library_asset_kind()),
                    pinned_revision: None,
                },
                definition: imported.definition.id,
            },
            slot: Default::default(),
        },
        imported.definition.main_event_graph.unwrap(),
    );
    let host = import_bytes(
        &mut app,
        "P6SharedHost.bp",
        encode_program(&host_document).unwrap(),
    );
    let graph = imported.definition.main_event_graph.unwrap();
    let print = imported
        .definition
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.title == "P6 Shared print 42")
        .unwrap()
        .id;
    let outcome = app
        .project_controller
        .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: host.to_string(),
        }]);
    settle(&mut app, Some(outcome));
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    ready_configuration(&mut app);
    SharedFixture {
        directory,
        app,
        host,
        library,
        graph,
        definition: imported.definition.id,
        print,
    }
}

#[test]
fn p6_shared_code_endpoint_freeze_restart_and_personal_breakpoint_never_write_authority() {
    let SharedFixture {
        directory: _directory,
        mut app,
        host,
        library,
        graph,
        definition,
        print,
    } = shared_fixture();
    let before = [author(&app, host), author(&app, library)];
    let history = app.project_controller.history_state_for_test();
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
                    project: before[0].project,
                    asset: library,
                    definition,
                    graph,
                    node: print,
                },
                enabled: true,
            },
        )
        .unwrap();
    let mut previous = None;
    for _ in 0..2 {
        prepare_main(&mut app);
        let run_id = app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe()
            .run;
        assert_ne!(Some(run_id), previous);
        previous = Some(run_id);
        for attempt in 0..64 {
            tick(&mut app, Duration::ZERO);
            if app
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .unwrap()
                .run
                .observe()
                .state
                == RunState::Paused
            {
                break;
            }
            assert!(attempt < 63, "Shared real print breakpoint did not hit");
        }
        {
            let shared = app.application_run_ui.shared.borrow();
            let run = &shared.as_ref().unwrap().run;
            let lease = run.session().debug_selection().unwrap();
            let targets = run.session().debug_targets(1024).unwrap();
            let selected = targets
                .iter()
                .find(|target| target.scope == lease.scope)
                .unwrap();
            assert_eq!(
                selected.code_source.unwrap().resource.resource,
                library.into_raw()
            );
            assert_eq!(selected.endpoint_source.unwrap().resource, host.into_raw());
            assert_ne!(
                selected.code_source.unwrap().resource,
                selected.endpoint_source.unwrap()
            );
            let frames = run
                .session()
                .debug_frames(&lease, DebugSnapshotLimits::default())
                .unwrap();
            assert_eq!(frames.pause.cursor.source.node, Some(print));
        }
        assert_eq!([author(&app, host), author(&app, library)], before);
        app.poll_runtime_debugger();
        app.open_runtime_debugger().unwrap();
        advance(&mut app, DebugCommand::Continue);
        for attempt in 0..64 {
            if app
                .application_run_ui
                .shared
                .borrow()
                .as_ref()
                .unwrap()
                .run
                .observe()
                .state
                == RunState::Completed
            {
                break;
            }
            tick(&mut app, Duration::ZERO);
            assert!(attempt < 63);
        }
        let messages = app
            .application_run_ui
            .shared
            .borrow_mut()
            .as_mut()
            .unwrap()
            .host
            .take_outputs();
        assert_eq!(messages.len(), 2);
        assert!(messages.iter().all(|message| message.message.text == "42"));
        assert!(
            messages
                .iter()
                .all(|message| message.message.source.owner.resource == library.into_raw())
        );
        if let Some(close) = app.shared_event_navigation.close {
            assert!(
                app.shared_event_action(&eui::UiAction::new(close, eui::UiActionKind::Activated)),
                "close the real read-only source before restart"
            );
        }
        app.stop_application_run();
    }
    assert_eq!([author(&app, host), author(&app, library)], before);
    assert_eq!(app.project_controller.history_state_for_test(), history);
}
fn ui_button_fixture() -> UiFixture {
    std::fs::create_dir_all(ARTIFACT_ROOT).unwrap();
    let directory = tempfile::Builder::new()
        .prefix("ui-button-")
        .tempdir_in(ARTIFACT_ROOT)
        .unwrap();
    let mut app =
        CellEditor::new_with_platform(PlatformCapabilities::for_platform(PlatformKind::Windows));
    app.project_controller
        .set_user_state_root_for_test(directory.path().join("user-state"));
    let outcome = app
        .project_controller
        .create_project(ProjectSelection::NativePath(
            directory
                .path()
                .join("p6-ui-button.cell")
                .to_string_lossy()
                .into_owned(),
        ));
    settle(&mut app, Some(outcome));
    let seed = create_asset(&mut app, ProjectAssetTemplate::Ui);
    open(&mut app, seed);
    let outcome = app.project_controller.ui_create_widget("Button", None);
    settle(&mut app, Some(outcome));
    let snapshot = app.project_controller.ui_snapshot().unwrap();
    let document = snapshot.document.as_ref().unwrap();
    let button = document
        .nodes
        .values()
        .find(|node| node.tag == "Button")
        .unwrap()
        .id;
    let intent = ui_editor_frontend::author_view::UiEventHandlerIntent {
        project: snapshot.project,
        asset: seed,
        project_revision: snapshot.project_revision,
        root: document.root,
        revision: snapshot.document_revision,
        target: Some(button),
        host_event: "ui.activate".into(),
        action: ui_editor_frontend::author_view::UiEventHandlerAction::Ensure,
    };
    let outcome = app.project_controller.ui_ensure_event_handler(&intent);
    settle(&mut app, Some(outcome));
    let seed_author = author(&app, seed);
    let adapter = ui_editor::UiProjectAdapter::new();
    let mut layout = adapter.decode_layout(&seed_author.document.bytes).unwrap();
    layout.title = "P6 Button: nested Function 42, then delayed Task 42".into();
    let definition = layout
        .attachment
        .as_mut()
        .unwrap()
        .inline_definition_mut()
        .unwrap();
    let handler = definition
        .handlers
        .iter()
        .find(|handler| handler.host_event == "ui.activate")
        .unwrap()
        .clone();
    let inner = local_function(definition, "P6 Inner Add One");
    let one = node(
        definition,
        inner.graph,
        NodeTemplate::Float,
        NodeProperty::Float(1.),
        "P6 inner one",
        [0., 240.],
    );
    let add = node(
        definition,
        inner.graph,
        NodeTemplate::Add,
        NodeProperty::None,
        "P6 inner add one",
        [250., 200.],
    );
    wire(
        definition,
        inner.graph,
        inner.entry,
        &inner.argument.to_string(),
        add,
        "a",
    );
    wire(definition, inner.graph, one, "value", add, "b");
    wire(
        definition,
        inner.graph,
        add,
        "result",
        inner.returned,
        &inner.result.to_string(),
    );
    wire(
        definition,
        inner.graph,
        inner.entry,
        "then",
        inner.returned,
        "exec",
    );
    let outer = local_function(definition, "P6 Outer Calls Inner");
    let nested = node(
        definition,
        outer.graph,
        NodeTemplate::CallFunction,
        NodeProperty::Export(Some(inner.export)),
        "P6 nested real function call",
        [250., 0.],
    );
    wire(definition, outer.graph, outer.entry, "then", nested, "exec");
    wire(
        definition,
        outer.graph,
        outer.entry,
        &outer.argument.to_string(),
        nested,
        &inner.argument.to_string(),
    );
    wire(
        definition,
        outer.graph,
        nested,
        "then",
        outer.returned,
        "exec",
    );
    wire(
        definition,
        outer.graph,
        nested,
        &inner.result.to_string(),
        outer.returned,
        &outer.result.to_string(),
    );
    let task_graph = SystemIdGenerator.generate();
    definition.graphs.push(GraphDefinition {
        id: task_graph,
        name: "P6 Delayed Task".into(),
        locals: vec![],
        data: Default::default(),
    });
    let task = SystemIdGenerator.generate();
    definition.interfaces.push(InterfaceDeclaration {
        id: task,
        name: "P6 delayed 42".into(),
        kind: InterfaceKind::Task,
        purity: FunctionPurity::Impure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![],
        outputs: vec![],
        graph: Some(task_graph),
        variable: None,
        event: None,
    });
    let task_entry = node(
        definition,
        task_graph,
        NodeTemplate::BeginPlay,
        NodeProperty::None,
        "P6 task entry",
        [0., 0.],
    );
    let task_return = node(
        definition,
        task_graph,
        NodeTemplate::Return,
        NodeProperty::Export(Some(task)),
        "P6 task return",
        [900., 0.],
    );
    let delay = node(
        definition,
        task_graph,
        NodeTemplate::Delay,
        NodeProperty::Duration(WAIT.as_secs_f64()),
        "P6 genuine Delay",
        [250., 0.],
    );
    let delayed_print = node(
        definition,
        task_graph,
        NodeTemplate::PrintString,
        NodeProperty::for_template(NodeTemplate::PrintString),
        "P6 delayed print 42",
        [550., 0.],
    );
    let forty_two = node(
        definition,
        task_graph,
        NodeTemplate::Float,
        NodeProperty::Float(42.),
        "P6 delayed literal 42",
        [250., 240.],
    );
    wire(definition, task_graph, task_entry, "then", delay, "exec");
    wire(
        definition,
        task_graph,
        delay,
        "completed",
        delayed_print,
        "exec",
    );
    wire(
        definition,
        task_graph,
        forty_two,
        "value",
        delayed_print,
        "value",
    );
    wire(
        definition,
        task_graph,
        delayed_print,
        "then",
        task_return,
        "exec",
    );
    let call = node(
        definition,
        handler.graph,
        NodeTemplate::CallFunction,
        NodeProperty::Export(Some(outer.export)),
        "P6 button calls Outer",
        [250., 0.],
    );
    let forty_one = node(
        definition,
        handler.graph,
        NodeTemplate::Float,
        NodeProperty::Float(41.),
        "P6 button argument 41",
        [0., 240.],
    );
    let print = node(
        definition,
        handler.graph,
        NodeTemplate::PrintString,
        NodeProperty::for_template(NodeTemplate::PrintString),
        "P6 function result 42",
        [550., 0.],
    );
    let run_task = node(
        definition,
        handler.graph,
        NodeTemplate::CallTask,
        NodeProperty::Export(Some(task)),
        "P6 button calls delayed Task",
        [900., 0.],
    );
    wire(
        definition,
        handler.graph,
        handler.entry,
        "then",
        call,
        "exec",
    );
    wire(
        definition,
        handler.graph,
        forty_one,
        "value",
        call,
        &outer.argument.to_string(),
    );
    wire(definition, handler.graph, call, "then", print, "exec");
    wire(
        definition,
        handler.graph,
        call,
        &outer.result.to_string(),
        print,
        "value",
    );
    wire(definition, handler.graph, print, "then", run_task, "exec");
    let bytes = adapter.encode_layout(&layout).unwrap();
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    replace_current_ui_author(&mut app, seed, bytes);
    let asset = seed;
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
    ready_configuration(&mut app);
    UiFixture {
        directory,
        app,
        asset,
    }
}

fn frame(app: &mut CellEditor, delta: f32) {
    let input = input::UiInputCollector::default().next_frame_with_delta(None, delta);
    let output = app.update(&input, math::Vec2::new(1440., 1000.));
    app.process_frame(output, math::Vec2::new(1440., 1000.));
}

fn author_scene_frame(
    app: &mut CellEditor,
    input: &eui::UiInputFrame,
    actions: Vec<eui::UiAction>,
) {
    let size = math::Vec2::new(1440., 1000.);
    let mut output = app.update(input, size);
    output.actions = actions;
    app.process_frame(output, size);
}
fn scene_x(app: &CellEditor, value: f64) -> eui::UiAction {
    eui::UiAction::new(
        app.declarative.output().id("scene-position-x").unwrap(),
        eui::UiActionKind::ValueChanged,
    )
    .with_value(eui::UiActionValue::Number(value))
}

#[test]
fn p6_scene_gui_draft_commit_cancel_and_formal_command_share_one_authority() {
    let SceneFixture {
        directory: _directory,
        mut app,
        scene,
        ..
    } = scene_lifecycle_fixture();
    open(&mut app, scene);
    app.inspector_owner = InspectorOwner::Editor;
    let target = app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .entities
        .values()
        .find(|entity| entity.name == "P6 live Host entity")
        .unwrap()
        .id;
    let outcome = app.project_controller.select_scene_entity(target);
    settle(&mut app, Some(outcome));
    app.refresh_scene_ui();
    frame(&mut app, 0.);
    settle(&mut app, None);
    let before = author(&app, scene);
    let history = app.project_controller.history_state_for_test();
    let revision = app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .author_revision;
    let mut input = input::UiInputCollector::default();
    input.primary_pressed();
    for value in [2., 3., 7.] {
        let action = scene_x(&app, value);
        author_scene_frame(
            &mut app,
            &input.next_frame_with_delta(None, 0.),
            vec![action],
        );
        assert_eq!(
            author(&app, scene),
            before,
            "continuous Draft must not rewrite accepted author bytes"
        );
        assert_eq!(app.project_controller.history_state_for_test(), history);
        assert_eq!(
            app.project_controller
                .scene_snapshot()
                .unwrap()
                .author_revision,
            revision
        );
        assert_eq!(
            app.project_controller
                .scene_snapshot()
                .unwrap()
                .scene
                .transform(target)
                .unwrap()
                .translation,
            [0., 0., 0.]
        );
    }
    input.primary_released();
    author_scene_frame(&mut app, &input.next_frame_with_delta(None, 0.), vec![]);
    settle(&mut app, None);
    assert_eq!(
        app.project_controller
            .scene_snapshot()
            .unwrap()
            .author_revision,
        revision + 1
    );
    assert_eq!(
        app.project_controller.history_state_for_test().undo_len,
        history.undo_len + 1
    );
    let gui = app
        .project_controller
        .scene_snapshot()
        .unwrap()
        .scene
        .transform(target)
        .unwrap()
        .clone();
    assert_eq!(gui.translation, [7., 0., 0.]);
    let outcome = app
        .project_controller
        .handle("project", ProjectExplorerAction::Undo);
    settle(&mut app, Some(outcome));
    let undo_len = app.project_controller.history_state_for_test().undo_len;
    let outcome = app.project_controller.scene_set_translation([7., 0., 0.]);
    settle(&mut app, Some(outcome));
    assert_eq!(
        app.project_controller
            .scene_snapshot()
            .unwrap()
            .scene
            .transform(target)
            .unwrap(),
        &gui
    );
    assert_eq!(
        app.project_controller.history_state_for_test().undo_len,
        undo_len + 1
    );
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let accepted = author(&app, scene);
    let accepted_history = app.project_controller.history_state_for_test();
    input.primary_pressed();
    let action = scene_x(&app, 99.);
    author_scene_frame(
        &mut app,
        &input.next_frame_with_delta(None, 0.),
        vec![action],
    );
    input.key_input(input::UiInputKey::Escape, true, false);
    author_scene_frame(&mut app, &input.next_frame_with_delta(None, 0.), vec![]);
    input.primary_released();
    author_scene_frame(&mut app, &input.next_frame_with_delta(None, 0.), vec![]);
    settle(&mut app, None);
    assert_eq!(author(&app, scene), accepted);
    assert_eq!(
        app.project_controller.history_state_for_test(),
        accepted_history
    );
}

#[test]
fn p6_stale_blueprint_command_rejects_conflict_without_losing_accepted_edit() {
    use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditKind};
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Function);
    let stale = app.project_controller.blueprint_edit_context().unwrap();
    app.apply_blueprint_action(BlueprintEditAction {
        context: stale,
        kind: BlueprintEditKind::SetProperty {
            node: ids.print,
            name: "blueprint.title".into(),
            value: cell_semantics::SemanticValue::Text("P6 accepted title".into()),
        },
    });
    settle(&mut app, None);
    let accepted = author(&app, ids.caller);
    let history = app.project_controller.history_state_for_test();
    let outcome = app
        .project_controller
        .apply_blueprint_edit(BlueprintEditAction {
            context: stale,
            kind: BlueprintEditKind::SetProperty {
                node: ids.print,
                name: "blueprint.title".into(),
                value: cell_semantics::SemanticValue::Text("P6 stale overwrite must fail".into()),
            },
        });
    assert!(
        outcome.error_code.is_some(),
        "a stale formal author command must not be silently rebased"
    );
    assert_eq!(author(&app, ids.caller), accepted);
    assert_eq!(app.project_controller.history_state_for_test(), history);
}

fn source_file_hashes(root: &std::path::Path) -> std::collections::BTreeMap<String, String> {
    let mut pending = vec![root.to_path_buf()];
    let mut files = std::collections::BTreeMap::new();
    let mut bytes = 0usize;
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let metadata = entry.file_type().unwrap();
            assert!(!metadata.is_symlink());
            if metadata.is_dir() {
                pending.push(path);
                continue;
            }
            let relative = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if relative.contains("lock") || relative.contains("lease") {
                continue;
            }
            let payload = std::fs::read(&path).unwrap();
            bytes += payload.len();
            assert!(
                files.len() < 4096 && bytes <= 64 * 1024 * 1024,
                "QA source manifest is bounded"
            );
            files.insert(relative, db::BlobId::for_bytes(&payload).to_string());
        }
    }
    files
}
fn retain_qa(
    directory: tempfile::TempDir,
    mut app: CellEditor,
    project_name: &str,
    role: &str,
    assets: &[db::AssetId],
    portable_ui: Option<db::AssetId>,
) {
    let project = directory.path().join(project_name);
    let before = source_file_hashes(&project);
    prepare_main(&mut app);
    let frozen = {
        let shared = app.application_run_ui.shared.borrow();
        let input = shared.as_ref().unwrap().run.prepared_input();
        input.programs.iter().map(|(key, program)| serde_json::json!({
            "asset":key.asset,"pinned":key.pinned,
            "code_source":program.definition_source.map(crate::automation::debug_output::definition),
            "endpoint_source":crate::run_compile::frozen_reference(&input.frozen,key.asset,key.pinned).ok().map(crate::automation::debug_output::resource),
            "catalog_asset_fingerprint":input.frozen.assets.get(key).map(|asset|asset.fingerprint),
        })).collect::<Vec<_>>()
    };
    app.stop_application_run();
    let after = source_file_hashes(&project);
    assert_eq!(
        after, before,
        "preparing/stopping QA must not change source/HEAD bytes"
    );
    let documents = assets
        .iter()
        .map(|asset| author(&app, *asset))
        .collect::<Vec<_>>();
    let session = app.project_controller.application_run_source().unwrap().0;
    let entries = assets
        .iter()
        .copied()
        .map(|id| cell_project::ProjectEntryRef::Asset { id })
        .collect::<Vec<_>>();
    let package = pollster::block_on(cell_project::export_resource_package(
        session.as_ref(),
        &entries,
        OperationContext::default(),
    ))
    .unwrap();
    cell_project::validate_resource_package(&package.bytes).unwrap();
    std::fs::write(
        directory.path().join("P6Resources.cellpack"),
        &package.bytes,
    )
    .unwrap();
    let export = directory.path().join("author-assets");
    std::fs::create_dir_all(&export).unwrap();
    for document in &documents {
        std::fs::write(
            export.join(format!("{}.json", document.asset)),
            &document.document.bytes[..],
        )
        .unwrap();
    }
    if let Some(ui) = portable_ui {
        std::fs::write(
            directory.path().join("P6Button.eui"),
            &author(&app, ui).document.bytes[..],
        )
        .unwrap();
    }
    let metadata = serde_json::json!({
        "phase":"P6","baseline":"2fe233820f083d2a7999b50b069d7450a3bfd60c",
        "role":role,"project":project,"user_state":directory.path().join("user-state"),
        "source_files_before_runtime":before,"source_files_after_runtime":after,"frozen_sources":frozen,
        "author_sources":documents.iter().map(|document|serde_json::json!({
            "asset":document.asset,"saved_revision":document.saved_revision,
            "fingerprint":db::BlobId::for_bytes(&document.document.bytes),
        })).collect::<Vec<_>>(),
        "portable_single_ui":portable_ui.is_some(),
        "web_origin":"http://127.0.0.1:18116",
        "resource_package":directory.path().join("P6Resources.cellpack"),
        "web_recipe":"GUI New Project in the isolated IndexedDB origin, Import Resource Package P6Resources.cellpack; select the actual imported main asset, Run. Resource package carries actual kinds and rewrites identities/references. Raw ImportFiles .eui is classified Binary, not a supported UI import.",
        "run_prepared":true,"native_gui_verified":false,"web_gui_verified":false,
        "not_covered":"GPU pixels, native/browser physical input and storage acceptance are Main's separate gates; no claim for unsupported Host operations.",
    });
    std::fs::write(
        directory.path().join("fixture.json"),
        serde_json::to_vec_pretty(&metadata).unwrap(),
    )
    .unwrap();
    eprintln!(
        "P6_QA role={role} project={} user_state={} metadata={}",
        project.display(),
        directory.path().join("user-state").display(),
        directory.path().join("fixture.json").display()
    );
    drop(app);
    let _retained = directory.keep();
}

#[test]
fn p6_keep_independent_current_format_native_web_qa_when_requested() {
    if std::env::var("CELL_BLUEPRINT_DEBUG_P6_QA_KEEP").as_deref() != Ok("1") {
        return;
    }
    for kind in [
        FixtureKind::Function,
        FixtureKind::Task,
        FixtureKind::NestedFunction,
    ] {
        let Fixture {
            directory,
            app,
            ids,
        } = fixture(kind);
        retain_qa(
            directory,
            app,
            &format!("p6-{}.cell", kind.label()),
            kind.label(),
            &[ids.caller, ids.child, ids.leaf],
            None,
        );
    }
}
#[test]
fn p6_keep_portable_ui_qa_when_requested() {
    if std::env::var("CELL_BLUEPRINT_DEBUG_P6_QA_KEEP").as_deref() != Ok("1") {
        return;
    }
    let UiFixture {
        directory,
        app,
        asset,
    } = ui_button_fixture();
    retain_qa(
        directory,
        app,
        "p6-ui-button.cell",
        "portable-ui-nested-function-and-task",
        &[asset],
        Some(asset),
    );
}
#[test]
fn p6_keep_shared_qa_when_requested() {
    if std::env::var("CELL_BLUEPRINT_DEBUG_P6_QA_KEEP").as_deref() != Ok("1") {
        return;
    }
    let SharedFixture {
        directory,
        app,
        host,
        library,
        ..
    } = shared_fixture();
    retain_qa(
        directory,
        app,
        "p6-function.cell",
        "shared-library",
        &[host, library],
        None,
    );
}
#[test]
fn p6_keep_scene_prefab_qa_when_requested() {
    if std::env::var("CELL_BLUEPRINT_DEBUG_P6_QA_KEEP").as_deref() != Ok("1") {
        return;
    }
    let SceneFixture {
        directory,
        app,
        scene,
        prefab,
    } = scene_lifecycle_fixture();
    retain_qa(
        directory,
        app,
        "p6-function.cell",
        "scene-prefab-lifecycle-and-host-transform",
        &[scene, prefab],
        None,
    );
}
fn prepare_main(app: &mut CellEditor) {
    app.start_application_run().unwrap_or_else(|error| {
        let modals = [
            app.ids.project_modal,
            app.ids.effect_binding_modal,
            app.declarative.output().id("shared-event-modal").unwrap(),
        ]
        .map(|id| {
            (
                id,
                app.declarative.runtime().scene().with_widget(id, |w| {
                    w.as_any()
                        .downcast_ref::<eui::Modal>()
                        .is_some_and(eui::Modal::is_visible)
                }),
            )
        });
        panic!("P6 formal Run rejected: {error}; modals={modals:?}");
    });
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.application_run_ui.preparing.is_some() || app.application_run_ui.tasks.is_pending() {
        EuiApplication::service_host_work(app);
        assert!(
            Instant::now() < deadline,
            "{}",
            app.application_run_ui.status
        );
        std::thread::yield_now();
    }
    assert!(
        app.application_run_ui.shared.borrow().is_some(),
        "P6 formal Run preparation did not install: {}",
        app.application_run_ui.status
    );
}

fn activate_runtime_button(app: &mut CellEditor) {
    use crate::automation::{RuntimeIntent, RuntimeUiAction};
    frame(app, 0.);
    frame(app, 0.);
    let owner = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .root_owner()
        .into();
    let observed = app
        .automation_runtime_intent(
            "P6 observe Button".into(),
            RuntimeIntent::UiObserve { owner },
        )
        .unwrap();
    let target = observed["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["tag"] == "Button")
        .unwrap();
    app.automation_runtime_intent(
        "P6 focus Button".into(),
        RuntimeIntent::UiPerform {
            owner,
            expected_generation: target["input_generation"].as_str().unwrap().into(),
            target: serde_json::from_value(target["target"].clone()).unwrap(),
            action: RuntimeUiAction::Focus,
        },
    )
    .unwrap();
    frame(app, 0.);
    let observed = app
        .automation_runtime_intent(
            "P6 reobserve Button".into(),
            RuntimeIntent::UiObserve { owner },
        )
        .unwrap();
    let target = observed["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["tag"] == "Button")
        .unwrap();
    app.automation_runtime_intent(
        "P6 activate Button".into(),
        RuntimeIntent::UiPerform {
            owner,
            expected_generation: target["input_generation"].as_str().unwrap().into(),
            target: serde_json::from_value(target["target"].clone()).unwrap(),
            action: RuntimeUiAction::Activate,
        },
    )
    .unwrap();
}

#[test]
fn p6_portable_ui_button_runs_nested_functions_then_one_delayed_task_without_author_changes() {
    let UiFixture {
        directory: _directory,
        mut app,
        asset,
    } = ui_button_fixture();
    let before = author(&app, asset);
    let history = app.project_controller.history_state_for_test();
    prepare_main(&mut app);
    activate_runtime_button(&mut app);
    for _ in 0..32 {
        tick(&mut app, Duration::ZERO);
    }
    let first = app
        .application_run_ui
        .shared
        .borrow_mut()
        .as_mut()
        .unwrap()
        .host
        .take_outputs();
    assert_eq!(first.len(), 2);
    assert!(first.iter().all(|output| output.message.text == "42"));
    for _ in 0..8 {
        tick(&mut app, Duration::ZERO);
    }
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
    tick(&mut app, WAIT);
    for _ in 0..16 {
        tick(&mut app, Duration::ZERO);
    }
    let second = app
        .application_run_ui
        .shared
        .borrow_mut()
        .as_mut()
        .unwrap()
        .host
        .take_outputs();
    assert_eq!(second.len(), 2);
    assert!(second.iter().all(|output| output.message.text == "42"));
    assert_ne!(first[0].message.call, second[0].message.call);
    assert_eq!(author(&app, asset), before);
    assert_eq!(app.project_controller.history_state_for_test(), history);
    app.stop_application_run();
    assert!(app.application_run_ui.shared.borrow().is_none());
}

#[test]
fn p6_completed_history_gui_status_uses_exact_terminal_lease() {
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Function);
    let before = documents(&app, &ids);
    start(&mut app, &ids);
    complete_and_assert_42(&mut app, &ids);
    let terminal = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .session()
        .debug_history(32)
        .unwrap()
        .into_iter()
        .find(|entry| {
            entry
                .code_source
                .is_some_and(|source| source.resource.resource == ids.child.into_raw())
                && matches!(entry.state, cell_runtime::DebugTargetState::Completed)
        })
        .unwrap();
    select_history_through_gui(
        &mut app,
        terminal.lease.scope,
        "保留现场：调用已完成，只读。",
    );
    assert_eq!(documents(&app, &ids), before);
    app.stop_application_run();
    assert!(app.application_run_ui.shared.borrow().is_none());
}

#[test]
fn p6_retired_live_call_does_not_select_the_waiting_task_at_its_old_index() {
    let UiFixture {
        directory: _directory,
        mut app,
        asset,
    } = ui_button_fixture();
    let author_before = author(&app, asset);
    let history_before = app.project_controller.history_state_for_test();
    prepare_main(&mut app);
    activate_runtime_button(&mut app);
    for _ in 0..32 {
        tick(&mut app, Duration::ZERO);
    }
    let first = {
        let shared = app.application_run_ui.shared.borrow();
        let targets = shared
            .as_ref()
            .unwrap()
            .run
            .session()
            .debug_targets(1024)
            .unwrap();
        assert_eq!(targets.len(), 1);
        assert!(matches!(
            targets[0].state,
            cell_runtime::DebugTargetState::Waiting
        ));
        targets[0].clone()
    };
    activate_runtime_button(&mut app);
    for _ in 0..32 {
        tick(&mut app, Duration::ZERO);
    }
    let peer = {
        let shared = app.application_run_ui.shared.borrow();
        let targets = shared
            .as_ref()
            .unwrap()
            .run
            .session()
            .debug_targets(1024)
            .unwrap();
        assert_eq!(targets.len(), 2);
        assert_eq!(targets[0].scope, first.scope);
        let peer = targets
            .iter()
            .find(|target| target.scope != first.scope)
            .unwrap();
        assert!(matches!(
            peer.state,
            cell_runtime::DebugTargetState::Waiting
        ));
        peer.clone()
    };
    let proof = app.authorize_debug_access(DebugAccess::Control).unwrap();
    let lease = app.debug_pause_task(proof, first.task).unwrap();
    app.open_runtime_debugger().unwrap();
    app.debug_control_with_lease(proof, &lease, DebugCommand::Cancel)
        .unwrap();
    let terminal = {
        let shared = app.application_run_ui.shared.borrow();
        let session = shared.as_ref().unwrap().run.session();
        let targets = session.debug_targets(1024).unwrap();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].scope, peer.scope);
        assert!(matches!(
            targets[0].state,
            cell_runtime::DebugTargetState::Waiting
        ));
        assert!(session.debug_selection().is_none());
        session
            .debug_history(32)
            .unwrap()
            .into_iter()
            .find(|entry| entry.lease.scope == first.scope)
            .unwrap()
            .lease
    };
    let before_refresh = history_readonly_observation(&app, &terminal);
    assert!(app.debugger_ui.lease.is_none());
    // Cancel already cleared the lease. The ordinary lifecycle observation,
    // not an explicit Refresh or a second control, must retire the cached row.
    app.poll_runtime_debugger();
    assert_eq!(
        app.debugger_ui.status, "请选择一个调试调用。",
        "the retired selection must not borrow the genuine waiting peer at index zero"
    );
    assert!(app.debugger_ui.lease.is_none());
    assert_eq!(
        history_readonly_observation(&app, &terminal),
        before_refresh
    );
    app.poll_runtime_debugger();
    assert_eq!(app.debugger_ui.status, "请选择一个调试调用。");
    assert!(app.debugger_ui.lease.is_none());
    assert_eq!(
        history_readonly_observation(&app, &terminal),
        before_refresh
    );
    assert_eq!(author(&app, asset), author_before);
    assert_eq!(
        app.project_controller.history_state_for_test(),
        history_before
    );
    app.stop_application_run();
}

#[test]
fn p6_equal_count_task_replacement_retires_selection_and_preserves_terminal_history() {
    let UiFixture {
        directory: _directory,
        mut app,
        asset,
    } = ui_button_fixture();
    let author_before = author(&app, asset);
    let history_before = app.project_controller.history_state_for_test();
    prepare_main(&mut app);
    activate_runtime_button(&mut app);
    for _ in 0..32 {
        tick(&mut app, Duration::ZERO);
    }
    // The next real UI activation services the output route. Collect the first
    // immediate Print before that frame consumes it; do not weaken total count.
    let mut collected_outputs = app
        .application_run_ui
        .shared
        .borrow_mut()
        .as_mut()
        .unwrap()
        .host
        .take_outputs();
    assert_eq!(collected_outputs.len(), 2);
    let first = {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        let targets = live.run.session().debug_targets(1024).unwrap();
        assert_eq!(live.run.observe().tasks, 1);
        assert_eq!(targets.len(), 1);
        assert!(matches!(
            targets[0].state,
            cell_runtime::DebugTargetState::Waiting
        ));
        targets[0].clone()
    };
    let proof = app.authorize_debug_access(DebugAccess::Control).unwrap();
    app.debug_pause_task(proof, first.task).unwrap();
    app.open_runtime_debugger().unwrap();
    let source = app
        .debugger_ui
        .template_output_mut()
        .unwrap()
        .id("debug-continue")
        .unwrap();
    assert!(app.handle_debugger_action(&eui::UiAction::new(source, eui::UiActionKind::Activated)));
    assert!(app.debugger_ui.lease.is_none());
    assert!(app.debugger_ui.status.contains("等待"));

    // The helper's zero-delta frames still see the first waiting task. Its
    // final Activate queues a genuine second invocation, with no later poll.
    activate_runtime_button(&mut app);
    let cached_widget = app
        .debugger_ui
        .template_output_mut()
        .unwrap()
        .id("debug-continue")
        .unwrap();
    tick(&mut app, WAIT);
    for _ in 0..32 {
        tick(&mut app, Duration::ZERO);
    }
    let terminal = {
        let shared = app.application_run_ui.shared.borrow();
        let live = shared.as_ref().unwrap();
        let session = live.run.session();
        let targets = session.debug_targets(1024).unwrap();
        assert_eq!(
            live.run.observe().tasks,
            1,
            "replacement must keep the scalar count unchanged"
        );
        assert_eq!(targets.len(), 1);
        assert_ne!(targets[0].scope, first.scope);
        assert!(matches!(
            targets[0].state,
            cell_runtime::DebugTargetState::Waiting
        ));
        assert!(session.debug_selection().is_none());
        session
            .debug_history(32)
            .unwrap()
            .into_iter()
            .find(|entry| {
                entry.lease.scope == first.scope
                    && matches!(entry.state, cell_runtime::DebugTargetState::Completed)
            })
            .expect("the first real Delay task must have completed")
            .lease
    };
    assert!(
        app.debugger_ui.status.contains("等待"),
        "no debugger poll has retired the cached task yet"
    );
    let before_poll = history_readonly_observation(&app, &terminal);
    app.poll_runtime_debugger();
    assert_eq!(app.debugger_ui.status, "请选择一个调试调用。");
    assert!(app.debugger_ui.lease.is_none());
    assert_eq!(history_readonly_observation(&app, &terminal), before_poll);
    let refreshed_widget = app
        .debugger_ui
        .template_output_mut()
        .unwrap()
        .id("debug-continue")
        .unwrap();
    assert_ne!(
        refreshed_widget, cached_widget,
        "equal-count replacement must refresh the presented directory"
    );
    for _ in 0..3 {
        app.poll_runtime_debugger();
        assert_eq!(app.debugger_ui.status, "请选择一个调试调用。");
        assert_eq!(
            app.debugger_ui
                .template_output_mut()
                .unwrap()
                .id("debug-continue"),
            Some(refreshed_widget)
        );
        assert_eq!(history_readonly_observation(&app, &terminal), before_poll);
    }

    // Keep an actual terminal history selection while the replacement also
    // finishes. A live-directory change must not overwrite its retained status.
    let index = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .session()
        .debug_history(32)
        .unwrap()
        .iter()
        .position(|entry| entry.lease == terminal)
        .unwrap();
    let source = app
        .debugger_ui
        .template_output_mut()
        .unwrap()
        .id("debug-history-list")
        .unwrap();
    assert!(app.handle_debugger_action(
        &eui::UiAction::new(source, eui::UiActionKind::SelectionChanged).with_value(
            eui::UiActionValue::Selection {
                index,
                key: Some(eui::UiSelectionKey::Text(index.to_string())),
            },
        ),
    ));
    assert_eq!(app.debugger_ui.status, "保留现场：调用已完成，只读。");
    tick(&mut app, WAIT);
    for _ in 0..32 {
        tick(&mut app, Duration::ZERO);
    }
    assert_eq!(
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe()
            .tasks,
        0
    );
    let before_poll = history_readonly_observation(&app, &terminal);
    app.poll_runtime_debugger();
    assert_eq!(app.debugger_ui.status, "保留现场：调用已完成，只读。");
    assert_eq!(history_readonly_observation(&app, &terminal), before_poll);
    let terminal_widget = app
        .debugger_ui
        .template_output_mut()
        .unwrap()
        .id("debug-continue")
        .unwrap();
    for _ in 0..3 {
        app.poll_runtime_debugger();
        assert_eq!(app.debugger_ui.status, "保留现场：调用已完成，只读。");
        assert_eq!(
            app.debugger_ui
                .template_output_mut()
                .unwrap()
                .id("debug-continue"),
            Some(terminal_widget)
        );
        assert_eq!(history_readonly_observation(&app, &terminal), before_poll);
    }
    let outputs = app
        .application_run_ui
        .shared
        .borrow_mut()
        .as_mut()
        .unwrap()
        .host
        .take_outputs();
    collected_outputs.extend(outputs);
    assert_eq!(
        collected_outputs.len(),
        8,
        "two activations, each with one immediate and one delayed Print on two channels"
    );
    assert!(
        collected_outputs
            .iter()
            .all(|output| output.message.text == "42")
    );
    assert_eq!(author(&app, asset), author_before);
    assert_eq!(
        app.project_controller.history_state_for_test(),
        history_before
    );
    app.stop_application_run();
}

#[test]
fn p6_completed_host_wait_automatically_retires_status_without_explicit_refresh() {
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Task);
    let authors = documents(&app, &ids);
    let author_history = app.project_controller.history_state_for_test();
    start(&mut app, &ids);
    finish_child_ready_before_call(&mut app, &ids);
    for _ in 0..32 {
        tick(&mut app, Duration::ZERO);
    }
    let target = {
        let shared = app.application_run_ui.shared.borrow();
        let session = shared.as_ref().unwrap().run.session();
        let call = session
            .observe_public_calls()
            .into_iter()
            .find(|call| {
                call.kind == InterfaceKind::Task
                    && call.caller.instance == shared.as_ref().unwrap().run.root_instance().unwrap()
            })
            .expect("real caller must be waiting for its independent Task receipt");
        session
            .debug_targets(1024)
            .unwrap()
            .into_iter()
            .find(|target| {
                target.scope == call.caller
                    && matches!(target.state, cell_runtime::DebugTargetState::Waiting)
            })
            .unwrap()
    };
    let proof = app.authorize_debug_access(DebugAccess::Control).unwrap();
    let lease = app.debug_pause_task(proof, target.task).unwrap();
    {
        let shared = app.application_run_ui.shared.borrow();
        let run = &shared.as_ref().unwrap().run;
        assert_eq!(run.observe().state, RunState::Paused);
        assert_eq!(lease.scope, target.scope);
        assert!(matches!(
            run.session().debug_wait(&lease).unwrap().unwrap().kind,
            cell_runtime::DebugWaitKind::HostTask { .. }
        ));
    }
    app.open_runtime_debugger().unwrap();
    assert!(app.debugger_ui.status.contains("等待"));
    let continue_button = app
        .debugger_ui
        .template_output_mut()
        .unwrap()
        .id("debug-continue")
        .unwrap();
    assert!(app.handle_debugger_action(&eui::UiAction::new(
        continue_button,
        eui::UiActionKind::Activated
    )));
    assert!(app.debugger_ui.lease.is_none());
    assert!(
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .session()
            .debug_selection()
            .is_none()
    );
    assert!(
        app.debugger_ui.status.contains("等待"),
        "the real Task is not complete yet"
    );
    // Only ordinary execution advances the timer, Host creation and return.
    // No debugger refresh/poll occurs during this completion loop.
    tick(&mut app, WAIT);
    for attempt in 0..128 {
        let done = app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe()
            .tasks
            == 0;
        if done {
            break;
        }
        tick(&mut app, Duration::ZERO);
        assert!(attempt < 127, "real Task/Host completion did not drain");
    }
    let terminal = {
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        assert_ne!(live.run.observe().state, RunState::Paused);
        assert_eq!(live.run.observe().tasks, 0);
        assert!(live.run.session().debug_selection().is_none());
        let outputs = live.host.take_outputs();
        assert_eq!(outputs.len(), 2, "one real Print effect with two channels");
        for channel in [
            RuntimeMessageChannel::Screen,
            RuntimeMessageChannel::Console,
        ] {
            let output = outputs
                .iter()
                .find(|output| output.message.channel == channel)
                .unwrap();
            assert_eq!(output.message.text, "42");
            assert_eq!(output.message.scope, target.scope);
            assert_eq!(output.message.source.node, Some(ids.print));
        }
        live.run
            .session()
            .debug_history(32)
            .unwrap()
            .into_iter()
            .find(|entry| {
                entry.lease.scope == target.scope
                    && matches!(entry.state, cell_runtime::DebugTargetState::Completed)
            })
            .expect("the exact real caller must retain its Completed history")
            .lease
    };
    let before_poll = history_readonly_observation(&app, &terminal);
    app.poll_runtime_debugger();
    assert_eq!(app.debugger_ui.status, "当前没有活动调试调用。");
    assert!(app.debugger_ui.lease.is_none());
    assert_eq!(
        history_readonly_observation(&app, &terminal),
        before_poll,
        "retirement projection must not advance Run/clock/queue/history or author state"
    );
    for name in ["debug-continue", "debug-into", "debug-over", "debug-out"] {
        let id = app
            .debugger_ui
            .template_output_mut()
            .unwrap()
            .id(name)
            .unwrap();
        assert_eq!(
            app.declarative
                .runtime()
                .scene()
                .with_widget(id, |widget| widget.is_enabled()),
            Some(false)
        );
    }
    let idle_widget = app
        .debugger_ui
        .template_output_mut()
        .unwrap()
        .id("debug-continue")
        .unwrap();
    for _ in 0..3 {
        app.poll_runtime_debugger();
        assert_eq!(app.debugger_ui.status, "当前没有活动调试调用。");
        assert_eq!(
            app.debugger_ui
                .template_output_mut()
                .unwrap()
                .id("debug-continue"),
            Some(idle_widget),
            "an unchanged empty directory must not rebuild the debugger on idle frames"
        );
        assert_eq!(history_readonly_observation(&app, &terminal), before_poll);
    }
    assert_eq!(documents(&app, &ids), authors);
    assert_eq!(
        app.project_controller.history_state_for_test(),
        author_history
    );
    app.stop_application_run();
}

#[test]
fn p6_cancelled_history_gui_status_does_not_borrow_the_live_caller() {
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Task);
    let before = documents(&app, &ids);
    start(&mut app, &ids);
    finish_child_ready_before_call(&mut app, &ids);
    let mut target = None;
    for _ in 0..64 {
        tick(&mut app, Duration::ZERO);
        let shared = app.application_run_ui.shared.borrow();
        let session = shared.as_ref().unwrap().run.session();
        if session.observe().waiting >= 2 {
            target = session
                .observe_public_calls()
                .into_iter()
                .find(|call| call.kind == InterfaceKind::Task);
            if target.is_some() {
                break;
            }
        }
    }
    let call = target.unwrap();
    let task = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .session()
        .debug_targets(1024)
        .unwrap()
        .into_iter()
        .find(|target| target.scope == call.target)
        .unwrap()
        .task;
    let proof = app.authorize_debug_access(DebugAccess::Control).unwrap();
    let lease = app.debug_pause_task(proof, task).unwrap();
    app.debug_control_with_lease(proof, &lease, DebugCommand::Cancel)
        .unwrap();
    let terminal = app
        .application_run_ui
        .shared
        .borrow()
        .as_ref()
        .unwrap()
        .run
        .session()
        .debug_history(32)
        .unwrap()
        .into_iter()
        .find(|entry| entry.lease.scope == call.target)
        .unwrap_or_else(|| panic!("actual Cancel did not retain the exact child invocation {:?}; real caller={:?}, public ticket={:?}", call.target, call.caller, call.ticket));
    assert!(matches!(
        terminal.state,
        cell_runtime::DebugTargetState::Cancelled
    ));
    assert!(
        app.application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .session()
            .debug_targets(1024)
            .unwrap()
            .iter()
            .any(|target| target.scope == call.caller)
    );
    select_history_through_gui(
        &mut app,
        terminal.lease.scope,
        "保留现场：调用已取消，只读。",
    );
    assert_eq!(documents(&app, &ids), before);
    app.stop_application_run();
}

#[test]
fn p6_faulted_history_gui_status_uses_captured_fault_not_live_state() {
    let Fixture {
        directory: _directory,
        mut app,
        mut ids,
    } = fixture(FixtureKind::Function);
    let mut fault = decode_program(&author(&app, ids.child).document.bytes).unwrap();
    let definition = fault.attachment.inline_definition_mut().unwrap();
    let graph = definition
        .graphs
        .iter_mut()
        .find(|graph| graph.id == ids.body)
        .unwrap();
    graph
        .data
        .nodes
        .iter_mut()
        .find(|node| node.template == NodeTemplate::Add)
        .unwrap()
        .template = NodeTemplate::Divide;
    graph
        .data
        .nodes
        .iter_mut()
        .find(|node| node.template == NodeTemplate::Float)
        .unwrap()
        .property = NodeProperty::Float(0.);
    fault.validate().unwrap();
    let child = import(&mut app, "P6FaultChild.bp", &fault);
    let imported = decode_program(&author(&app, child).document.bytes).unwrap();
    let candidate = caller_program(
        decode_program(&author(&app, ids.leaf).document.bytes).unwrap(),
        ids.project,
        child,
        imported.attachment.inline_definition().unwrap(),
        FixtureKind::Function,
    );
    let caller = import(&mut app, "P6FaultCaller.bp", &candidate);
    ids.child = child;
    ids.caller = caller;
    let outcome = app
        .project_controller
        .set_selected_main_entrypoint(&[ProjectBrowserEntryRef {
            source_id: "project".into(),
            entry_key: caller.to_string(),
        }]);
    settle(&mut app, Some(outcome));
    let outcome = app.project_controller.save_project();
    settle(&mut app, Some(outcome));
    let before = documents(&app, &ids);
    start(&mut app, &ids);
    finish_child_ready_before_call(&mut app, &ids);
    let mut terminal = None;
    for _ in 0..64 {
        let shared = app.application_run_ui.shared.borrow();
        let run = &shared.as_ref().unwrap().run;
        terminal = run
            .session()
            .debug_history(32)
            .unwrap()
            .into_iter()
            .find(|entry| {
                entry
                    .code_source
                    .is_some_and(|source| source.resource.resource == child.into_raw())
                    && matches!(entry.state, cell_runtime::DebugTargetState::Faulted)
            });
        if terminal.is_some() {
            break;
        }
        drop(shared);
        tick(&mut app, Duration::ZERO);
    }
    let terminal =
        terminal.expect("real current imported Divide-by-zero must retain a Faulted child");
    select_history_through_gui(
        &mut app,
        terminal.lease.scope,
        "保留现场：调用已发生故障，只读。",
    );
    assert_eq!(documents(&app, &ids), before);
    app.stop_application_run();
}

#[test]
fn p6_inline_function_task_nested_execution_is_once_frozen_and_reopenable() {
    for kind in [
        FixtureKind::Function,
        FixtureKind::Task,
        FixtureKind::NestedFunction,
    ] {
        let Fixture {
            directory,
            mut app,
            ids,
        } = fixture(kind);
        let before = documents(&app, &ids);
        let history = app.project_controller.history_state_for_test();
        start(&mut app, &ids);
        if matches!(kind, FixtureKind::Task) {
            finish_child_ready_before_call(&mut app, &ids);
            for _ in 0..32 {
                tick(&mut app, Duration::ZERO);
            }
            tick(&mut app, WAIT);
        }
        let first = app
            .application_run_ui
            .shared
            .borrow()
            .as_ref()
            .unwrap()
            .run
            .observe()
            .run;
        complete_and_assert_42(&mut app, &ids);
        assert_eq!(documents(&app, &ids), before);
        assert_eq!(app.project_controller.history_state_for_test(), history);
        app.stop_application_run();
        let outcome = app.project_controller.close_project();
        settle(&mut app, Some(outcome));
        let outcome = app
            .project_controller
            .open_project(ProjectSelection::NativePath(
                directory
                    .path()
                    .join(format!("p6-{}.cell", kind.label()))
                    .to_string_lossy()
                    .into_owned(),
            ));
        settle(&mut app, Some(outcome));
        open(&mut app, ids.caller);
        ready_configuration(&mut app);
        let reopened = documents(&app, &ids);
        for (old, new) in before.iter().zip(&reopened) {
            assert_eq!(old.document.bytes, new.document.bytes);
            assert_eq!(old.saved_revision, new.saved_revision);
        }
        start(&mut app, &ids);
        assert_ne!(
            app.application_run_ui
                .shared
                .borrow()
                .as_ref()
                .unwrap()
                .run
                .observe()
                .run,
            first
        );
        if matches!(kind, FixtureKind::Task) {
            finish_child_ready_before_call(&mut app, &ids);
            for _ in 0..32 {
                tick(&mut app, Duration::ZERO);
            }
            tick(&mut app, WAIT);
        }
        complete_and_assert_42(&mut app, &ids);
        assert_eq!(documents(&app, &ids), reopened);
        app.stop_application_run();
    }
}
