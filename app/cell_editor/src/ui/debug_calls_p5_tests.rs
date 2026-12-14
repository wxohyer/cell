//! P5 App fixtures: current ProjectSession/import/codec, real child VMs and Host work.
//! This file owns its fixtures; no P4 project, helper or test is modified.
//! Run only after the P5 Core/Runtime implementation is ready.
use super::blueprint_tests::{create_asset, open, settle};
use super::debugger::DebugAccess;
use super::*;
use crate::command::ProjectSelection;
use crate::debug_breakpoints::{BreakpointRecord, BreakpointTarget};
use crate::project_controller::ProjectAssetTemplate;
use ::blueprint::{DebugCommand, DebugSnapshotLimits, RuntimeMessageChannel};
use blueprint_editor::*;
use blueprint_editor_frontend::debugger::{DebugSourceTarget, DebuggerIntent};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectDomainAssetReference,
};
use cell_runtime::{DebugTaskLease, RunState};
use cell_storage::OperationContext;
use eui_winit::{EuiApplication, PlatformKind};
use std::time::{Duration, Instant};

const ARTIFACT_ROOT: &str = "/Volumes/App/codex/cell-blueprint-debugging-20261011/p5";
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
        .unwrap_or_else(|error| panic!("configure P5 {title}: {error:?}"));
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
                "missing P5 {name} in {} ({:?})",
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
            "P5 async leaf resource",
        )),
        FixtureKind::Function | FixtureKind::NestedFunction => None,
    };
    let definition = program.attachment.inline_definition_mut().unwrap();
    let graph = SystemIdGenerator.generate();
    definition.graphs.push(GraphDefinition {
        id: graph,
        name: format!("P5 {} body", kind.label()),
        locals: vec![],
        data: Default::default(),
    });
    let export = SystemIdGenerator.generate();
    let argument = SystemIdGenerator.generate();
    let result = SystemIdGenerator.generate();
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "P5 increment".into(),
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
                "P5 async task entry",
                [0., 0.],
            );
            let returned = node(
                definition,
                graph,
                NodeTemplate::Return,
                NodeProperty::Export(Some(export)),
                "P5 async task return",
                [1300., 0.],
            );
            let parameter = node(
                definition,
                graph,
                NodeTemplate::EventParameter,
                NodeProperty::Parameter(Some(argument)),
                "P5 task argument",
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
        "P5 literal one",
        [220., 320.],
    );
    let add = node(
        definition,
        graph,
        NodeTemplate::Add,
        NodeProperty::None,
        "P5 add one",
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
                "P5 independent task Delay",
                [220., 0.],
            );
            let resource = node(
                definition,
                graph,
                NodeTemplate::GetBinding,
                NodeProperty::Binding(leaf_binding),
                "P5 frozen leaf resource",
                [500., 400.],
            );
            let create = host(
                definition,
                graph,
                ::blueprint::HostOperation::BlueprintCreate,
                "P5 task HostTask create leaf",
                [500., 0.],
            );
            let start = host(
                definition,
                graph,
                ::blueprint::HostOperation::BlueprintStart,
                "P5 task Host start leaf",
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
    let binding = resource_binding(&mut program, child, "P5 child resource and public endpoint");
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
        name: "P5 actual imported increment".into(),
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
        "P5 frozen child resource",
        [0., 250.],
    );
    let create = host(
        definition,
        main,
        ::blueprint::HostOperation::BlueprintCreate,
        "P5 create child",
        [250., 0.],
    );
    let start = host(
        definition,
        main,
        ::blueprint::HostOperation::BlueprintStart,
        "P5 start child",
        [550., 0.],
    );
    let argument = node(
        definition,
        main,
        NodeTemplate::Float,
        NodeProperty::Float(41.),
        "P5 argument forty one",
        [550., 250.],
    );
    // Release the caller's synchronous segment under ordinary scheduling so
    // the earlier child Ready handler can finish before StopWorld at PublicCall.
    let ready_delay = node(
        definition,
        main,
        NodeTemplate::Delay,
        NodeProperty::Duration(READY_WAIT.as_secs_f64()),
        "P5 dispatch child Ready before public call",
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
        "P5 public call",
        [850., 0.],
    );
    let print = node(
        definition,
        main,
        NodeTemplate::PrintString,
        NodeProperty::for_template(NodeTemplate::PrintString),
        "P5 print result",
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
    let binding = resource_binding(&mut program, leaf, "P5 nested actual leaf endpoint");
    let main = program.main_graph;
    let definition = program.attachment.inline_definition_mut().unwrap();
    let variable = SystemIdGenerator.generate();
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "P5 live leaf instance".into(),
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
        name: "P5 nested leaf Function".into(),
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
        "P5 nested leaf resource",
        [0., 240.],
    );
    let create = host(
        definition,
        main,
        ::blueprint::HostOperation::BlueprintCreate,
        "P5 Ready create nested leaf",
        [250., 0.],
    );
    let store = node(
        definition,
        main,
        NodeTemplate::SetVariable,
        NodeProperty::Variable(Some(variable)),
        "P5 Ready retain actual leaf",
        [550., 0.],
    );
    let start = host(
        definition,
        main,
        ::blueprint::HostOperation::BlueprintStart,
        "P5 Ready start nested leaf",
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
        "P5 nested actual target",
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
        "P5 nested public Function call",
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
                .join(format!("p5-{}.cell", kind.label()))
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
    let leaf = import(&mut app, "P5Leaf.bp", &leaf_program);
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
    let child = import(&mut app, "P5Child.bp", &candidate);
    // Relation validation sees the published, imported authority, including any
    // rewritten persistent IDs. Do not sign imports using the pre-import candidate.
    let child_author = author(&app, child);
    let imported_child = decode_program(&child_author.document.bytes).unwrap();
    let caller = import(
        &mut app,
        "P5Caller.bp",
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
        call: named(caller_def, imported_caller.main_graph, "P5 public call"),
        print: named(caller_def, imported_caller.main_graph, "P5 print result"),
        body_stop: named(
            child_def,
            body,
            match kind {
                FixtureKind::Function => "P5 add one",
                FixtureKind::Task => "P5 independent task Delay",
                FixtureKind::NestedFunction => "P5 nested public Function call",
            },
        ),
        host_create: match kind {
            FixtureKind::Function | FixtureKind::NestedFunction => None,
            FixtureKind::Task => Some(named(child_def, body, "P5 task HostTask create leaf")),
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
        assert!(Instant::now() < deadline, "P5 configuration did not load");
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
            "P5 prepare: {}",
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
                "P5_CHILD_READY_FINISHED observation={observation:?} root_wait={:?} child_tasks={child_tasks:?}",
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
    panic!("P5 caller did not reach PublicCall breakpoint");
}

fn advance(app: &mut CellEditor, command: DebugCommand) {
    app.authorize_debug_access(DebugAccess::Control).unwrap();
    let intent = match command {
        DebugCommand::StepInto => DebuggerIntent::Into,
        DebugCommand::StepOver => DebuggerIntent::Over,
        DebugCommand::StepOut => DebuggerIntent::Out,
        DebugCommand::Continue => DebuggerIntent::Continue,
        _ => panic!("P5 fixture only uses formal GUI stepping/continue"),
    };
    assert!(app.titlebar_debugger_control_enabled(intent));
    app.execute_titlebar_debugger_intent(intent).unwrap();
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
                eprintln!("P5_WAIT_PUBLIC_CALL call={call:?} target_owner_tasks={same_owner:?}");
            }
            eprintln!(
                "P5_WAIT_DIRECTORY observation={:?} selection={selection:?} targets={targets:?}",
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
            "P5 real GUI cross-call step stalled: {} / {:?}",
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
        assert!(attempt < 127, "P5 completion stalled: {:?}", run.observe());
    }
    let mut shared = app.application_run_ui.shared.borrow_mut();
    let live = shared.as_mut().unwrap();
    let outputs = live.host.take_outputs();
    assert!(
        live.run.observe().diagnostics.is_empty(),
        "P5 runtime diagnostics before output: {:?}",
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

#[test]
fn p5_public_function_real_child_returns_42_without_author_mutation() {
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Function);
    let before = documents(&app, &ids);
    let history = app.project_controller.history_state_for_test();
    start(&mut app, &ids);
    complete_and_assert_42(&mut app, &ids);
    assert_eq!(documents(&app, &ids), before);
    assert_eq!(app.project_controller.history_state_for_test(), history);
}

#[test]
fn p5_public_function_step_into_and_out_select_real_foreign_invocation() {
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Function);
    let before = documents(&app, &ids);
    let caller = pause_at_call(&mut app, &ids);
    // Flow BeforeNode precedes argument preparation. Preserve each real author
    // dependency checkpoint, and switch scope only after the actual Host begin.
    let callee = (0..32)
        .find_map(|_| {
            advance(&mut app, DebugCommand::StepInto);
            let selection = paused(&app);
            if selection.scope != caller.scope {
                return Some(selection);
            }
            let shared = app.application_run_ui.shared.borrow();
            let session = shared.as_ref().unwrap().run.session();
            let snapshot = session
                .debug_frames(&selection, DebugSnapshotLimits::default())
                .unwrap();
            assert_eq!(
                snapshot.definition_source.unwrap().resource.resource,
                ids.caller.into_raw()
            );
            assert_eq!(snapshot.pause.cursor.scope, caller.scope);
            assert_eq!(snapshot.pause.cursor.source.graph, ids.main);
            assert!(snapshot.pause.cursor.source.node.is_some());
            assert!(snapshot.frames.iter().all(|frame| frame.graph == ids.main));
            eprintln!(
                "P5_STEP_INTO_CALLER_DEPENDENCY cursor={:?}",
                snapshot.pause.cursor
            );
            None
        })
        .expect("bounded actual Node StepInto must reach the real public Function callee");
    {
        let shared = app.application_run_ui.shared.borrow();
        let session = shared.as_ref().unwrap().run.session();
        let snapshot = session
            .debug_frames(&callee, DebugSnapshotLimits::default())
            .unwrap();
        eprintln!(
            "P5_STEP_INTO scope={:?} code={:?} cursor={:?} chain={:?}",
            callee.scope,
            snapshot.definition_source,
            snapshot.pause.cursor,
            session.debug_call_chain(&callee, 64).unwrap()
        );
    }
    assert_ne!(callee.scope, caller.scope);
    assert_ne!(callee.scope.invocation, caller.scope.invocation);
    assert_ne!(callee.scope.instance, caller.scope.instance);
    assert_ne!(callee, caller);
    {
        let shared = app.application_run_ui.shared.borrow();
        let session = shared.as_ref().unwrap().run.session();
        let snapshot = session
            .debug_frames(&callee, DebugSnapshotLimits::default())
            .unwrap();
        assert_eq!(
            snapshot.definition_source.unwrap().resource.resource,
            ids.child.into_raw()
        );
        assert_eq!(
            snapshot.frames.len(),
            1,
            "foreign ancestry must not become fake VM frames"
        );
        assert_eq!(snapshot.frames[0].graph, ids.body);
        assert!(
            session
                .debug_frames(&caller, DebugSnapshotLimits::default())
                .is_err()
        );
    }
    advance(&mut app, DebugCommand::StepOut);
    let returned = paused(&app);
    assert_eq!(returned.scope, caller.scope);
    assert_ne!(returned, caller);
    assert_ne!(returned, callee);
    advance(&mut app, DebugCommand::Continue);
    complete_and_assert_42(&mut app, &ids);
    assert_eq!(documents(&app, &ids), before);
}

#[test]
fn p5_public_function_step_over_returns_to_real_caller_before_print() {
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Function);
    let caller = pause_at_call(&mut app, &ids);
    advance(&mut app, DebugCommand::StepOver);
    let returned = paused(&app);
    assert_eq!(returned.scope, caller.scope);
    assert_ne!(returned, caller);
    {
        let shared = app.application_run_ui.shared.borrow();
        let session = shared.as_ref().unwrap().run.session();
        let snapshot = session
            .debug_frames(&returned, DebugSnapshotLimits::default())
            .unwrap();
        assert_eq!(snapshot.pause.cursor.source.graph, ids.main);
        assert_eq!(snapshot.pause.cursor.source.node, Some(ids.print));
        assert_eq!(snapshot.frames.len(), 1);
        assert_eq!(snapshot.frames[0].graph, ids.main);
        assert!(
            session
                .debug_frames(&caller, DebugSnapshotLimits::default())
                .is_err()
        );
    }
    advance(&mut app, DebugCommand::Continue);
    complete_and_assert_42(&mut app, &ids);
}

#[test]
fn p5_public_task_keeps_independent_origin_across_delay_and_real_host_creation() {
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::Task);
    let before = documents(&app, &ids);
    let history = app.project_controller.history_state_for_test();
    start(&mut app, &ids);
    let mut accepted = None;
    finish_child_ready_before_call(&mut app, &ids);
    for _ in 0..128 {
        tick(&mut app, Duration::ZERO);
        let shared = app.application_run_ui.shared.borrow();
        let run = &shared.as_ref().unwrap().run;
        let calls = run.session().observe_public_calls();
        if let Some(call) = calls
            .into_iter()
            .find(|call| call.kind == InterfaceKind::Task)
            && run.observe().waiting >= 2
        {
            accepted = Some(call);
            break;
        }
    }
    let origin = accepted.expect("caller HostTask and callee Delay must both be real waits");
    assert_ne!(origin.caller, origin.target);
    assert_ne!(origin.caller.invocation, origin.target.invocation);
    assert_ne!(origin.caller.owner, origin.target.owner);
    assert_eq!(origin.ticket.instance, origin.caller.instance);
    assert_eq!(
        origin.caller_effect.as_ref().unwrap().invocation,
        origin.caller.invocation
    );
    let frozen_child;
    {
        let shared = app.application_run_ui.shared.borrow();
        let run = &shared.as_ref().unwrap().run;
        let targets = run
            .session()
            .debug_targets(run.session().limits().tasks)
            .unwrap();
        let caller = targets
            .iter()
            .find(|target| target.scope == origin.caller)
            .unwrap();
        let callee = targets
            .iter()
            .find(|target| target.scope == origin.target)
            .unwrap();
        assert_eq!(
            caller.code_source.unwrap().resource.resource,
            ids.caller.into_raw()
        );
        frozen_child = callee.code_source.unwrap();
        assert_eq!(frozen_child.resource.resource, ids.child.into_raw());
        assert_eq!(callee.endpoint_source.unwrap(), frozen_child.resource);
        assert_eq!(
            run.observe().owners,
            2,
            "Delay must precede leaf HostTask work"
        );
    }
    for _ in 0..8 {
        tick(&mut app, Duration::ZERO);
        let mut shared = app.application_run_ui.shared.borrow_mut();
        let live = shared.as_mut().unwrap();
        let calls = live.run.session().observe_public_calls();
        let current = calls
            .iter()
            .find(|call| call.target == origin.target)
            .unwrap();
        assert_eq!(current.caller, origin.caller);
        assert_eq!(current.ticket, origin.ticket);
        assert_eq!(current.caller_effect, origin.caller_effect);
        assert_eq!(live.run.observe().active_time, READY_WAIT);
        assert_eq!(live.run.observe().owners, 2);
        assert!(live.host.take_outputs().is_empty());
    }
    // Inspect the actual suspended Task through the App's shared private-debug
    // service. Changing selection must not dispatch either owner or advance time.
    let task = {
        let shared = app.application_run_ui.shared.borrow();
        let session = shared.as_ref().unwrap().run.session();
        session
            .debug_targets(session.limits().tasks)
            .unwrap()
            .into_iter()
            .find(|target| target.scope == origin.target)
            .unwrap()
            .task
    };
    let proof = app.authorize_debug_access(DebugAccess::Control).unwrap();
    app.debug_pause_task(proof, task).unwrap();
    let waiting = app.debug_inspection_model();
    assert!(waiting.wait_detail.contains("Delay"), "{waiting:?}");
    assert!(waiting.can_reveal_wait && !waiting.can_reveal_fault);
    let lease = paused(&app);
    app.execute_debug_inspection_intent(DebuggerIntent::RevealSource(DebugSourceTarget::Wait))
        .unwrap()
        .unwrap();
    let context = app
        .shared_event_navigation
        .views
        .as_ref()
        .unwrap()
        .debug_context()
        .unwrap();
    assert_eq!(
        (context.source, context.graph),
        (Some(frozen_child), ids.body)
    );
    let close = app.shared_event_navigation.close.unwrap();
    assert!(app.shared_event_action(&eui::UiAction::new(close, eui::UiActionKind::Activated)));
    assert_eq!(paused(&app), lease);
    {
        let shared = app.application_run_ui.shared.borrow();
        let session = shared.as_ref().unwrap().run.session();
        let snapshot = session
            .debug_frames(&paused(&app), DebugSnapshotLimits::default())
            .unwrap();
        assert_eq!(waiting.frames.len(), snapshot.frames.len());
        assert!(
            snapshot.frames.iter().all(|frame| frame.graph == ids.body),
            "waiting callee may retain real frames, never a fabricated caller frame"
        );
    }
    assert_eq!(waiting.causal.len(), 1);
    assert!(waiting.causal[0].contains("Task"));
    assert!(waiting.causal_detail.contains("P5Caller.bp"));
    assert!(waiting.causal_detail.contains("P5Child.bp"));
    app.execute_debug_inspection_intent(
        blueprint_editor_frontend::debugger::DebuggerIntent::SelectCaller,
    )
    .unwrap()
    .unwrap();
    assert_eq!(paused(&app).scope, origin.caller);
    assert!(
        app.execute_debug_inspection_intent(
            blueprint_editor_frontend::debugger::DebuggerIntent::SelectCaller
        )
        .unwrap()
        .is_err(),
        "the previous callee projection must reject delayed caller selection"
    );
    let caller_wait = app.debug_inspection_model();
    assert!(caller_wait.wait_detail.contains("Task"));
    {
        let shared = app.application_run_ui.shared.borrow();
        let session = shared.as_ref().unwrap().run.session();
        let snapshot = session
            .debug_frames(&paused(&app), DebugSnapshotLimits::default())
            .unwrap();
        assert_eq!(caller_wait.frames.len(), snapshot.frames.len());
        assert!(snapshot.frames.iter().all(|frame| frame.graph == ids.main));
    }
    {
        let shared = app.application_run_ui.shared.borrow();
        let run = &shared.as_ref().unwrap().run;
        assert_eq!(run.observe().active_time, READY_WAIT);
        assert_eq!(run.observe().owners, 2);
    }
    app.open_runtime_debugger().unwrap();
    advance(&mut app, DebugCommand::Continue);
    tick(&mut app, WAIT);
    complete_and_assert_42(&mut app, &ids);
    {
        let shared = app.application_run_ui.shared.borrow();
        let run = &shared.as_ref().unwrap().run;
        assert_eq!(
            run.observe().owners,
            3,
            "the task must execute a real BlueprintCreate Host effect"
        );
        let key = run.prepared_input().frozen.floating[&ids.child];
        assert_eq!(
            run.prepared_input().programs[&key].definition_source,
            Some(frozen_child)
        );
        let entries = run.session().debug_history(32).unwrap();
        let terminal = entries
            .iter()
            .find(|entry| entry.lease.scope == origin.target)
            .expect("the real completed Task must retain its incoming public relation");
        assert_eq!(terminal.calls.len(), 1);
        assert!(!terminal.calls_truncated);
        assert_eq!(terminal.calls[0].call.caller, origin.caller);
        assert_eq!(terminal.calls[0].call.target, origin.target);
        assert_eq!(terminal.calls[0].call.ticket, origin.ticket);
        assert_eq!(terminal.calls[0].target_code_source, Some(frozen_child));
    }
    assert_eq!(documents(&app, &ids), before);
    assert_eq!(app.project_controller.history_state_for_test(), history);
}

#[test]
fn p5_current_format_public_imports_and_resource_bindings_survive_save_reopen() {
    for kind in [FixtureKind::Function, FixtureKind::Task] {
        let Fixture {
            directory,
            mut app,
            ids,
        } = fixture(kind);
        let before = documents(&app, &ids);
        let outcome = app.project_controller.close_project();
        settle(&mut app, Some(outcome));
        let outcome = app
            .project_controller
            .open_project(ProjectSelection::NativePath(
                directory
                    .path()
                    .join(format!("p5-{}.cell", kind.label()))
                    .to_string_lossy()
                    .into_owned(),
            ));
        settle(&mut app, Some(outcome));
        open(&mut app, ids.caller);
        ready_configuration(&mut app);
        let reopened = documents(&app, &ids);
        for (expected, actual) in before.iter().zip(&reopened) {
            assert_eq!(actual.project, expected.project);
            assert_eq!(actual.asset, expected.asset);
            assert_eq!(actual.saved_revision, expected.saved_revision);
            assert_eq!(actual.document.bytes, expected.document.bytes);
        }
        start(&mut app, &ids);
        if matches!(kind, FixtureKind::Task) {
            finish_child_ready_before_call(&mut app, &ids);
            // Establish its registration barrier/deadline before advancing time.
            for _ in 0..32 {
                tick(&mut app, Duration::ZERO);
            }
            tick(&mut app, WAIT);
        }
        complete_and_assert_42(&mut app, &ids);
        assert_eq!(documents(&app, &ids), reopened);
    }
}

#[test]
fn p5_current_format_nested_public_functions_compile_execute_and_capture_real_chain() {
    let Fixture {
        directory: _directory,
        mut app,
        ids,
    } = fixture(FixtureKind::NestedFunction);
    let before = documents(&app, &ids);
    let history = app.project_controller.history_state_for_test();
    start(&mut app, &ids);
    complete_and_assert_42(&mut app, &ids);
    {
        let shared = app.application_run_ui.shared.borrow();
        let run = &shared.as_ref().unwrap().run;
        assert_eq!(run.observe().owners, 3);
        let entries = run.session().debug_history(32).unwrap();
        let leaf = entries
            .iter()
            .find(|entry| {
                entry
                    .code_source
                    .is_some_and(|source| source.resource.resource == ids.leaf.into_raw())
                    && entry.calls.len() == 2
            })
            .expect("actual imported Function -> public Function must retain two real links");
        assert!(!leaf.calls_truncated);
        assert!(
            leaf.calls
                .iter()
                .all(|row| row.call.kind == InterfaceKind::Function)
        );
        assert_eq!(leaf.calls[0].call.target, leaf.lease.scope);
        assert_eq!(leaf.calls[0].call.caller, leaf.calls[1].call.target);
        assert_ne!(
            leaf.calls[0].call.caller.invocation,
            leaf.calls[0].call.target.invocation
        );
        assert_ne!(
            leaf.calls[1].call.caller.invocation,
            leaf.calls[1].call.target.invocation
        );
        assert_eq!(
            leaf.calls[0].caller_code_source.unwrap().resource.resource,
            ids.child.into_raw()
        );
        assert_eq!(
            leaf.calls[0].target_code_source.unwrap().resource.resource,
            ids.leaf.into_raw()
        );
        assert_eq!(
            leaf.calls[1].caller_code_source.unwrap().resource.resource,
            ids.caller.into_raw()
        );
        eprintln!("P5_NESTED_CURRENT_FORMAT leaf={leaf:?}");
    }
    assert_eq!(documents(&app, &ids), before);
    assert_eq!(app.project_controller.history_state_for_test(), history);
}

#[test]
fn p5_keep_new_current_format_native_qa_projects_when_requested() {
    if std::env::var("CELL_BLUEPRINT_DEBUG_P5_QA_KEEP").as_deref() != Ok("1") {
        return;
    }
    for kind in [FixtureKind::Function, FixtureKind::Task] {
        let Fixture {
            directory,
            mut app,
            ids,
        } = fixture(kind);
        breakpoint(&mut app, &ids, ids.caller, ids.main, ids.call);
        breakpoint(&mut app, &ids, ids.child, ids.body, ids.body_stop);
        if let Some(host_create) = ids.host_create {
            breakpoint(&mut app, &ids, ids.child, ids.body, host_create);
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Some(outcome) = app.project_controller.poll_async() {
                assert!(outcome.error_code.is_none(), "{outcome:?}");
                app.apply_project_outcome(outcome);
            }
            let status = app.project_controller.breakpoint_persistence_status();
            assert!(status.error.is_none(), "{status:?}");
            if status.generation.is_some() && status.saved_generation == status.generation {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "P5 QA breakpoints did not save: {status:?}"
            );
            std::thread::yield_now();
        }
        // Prepare through the real App resolver without taking a VM tick. The
        // retained Native handoff includes the exact compiled/frozen closure.
        start(&mut app, &ids);
        let frozen_sources = {
            let shared = app.application_run_ui.shared.borrow();
            let input = shared.as_ref().unwrap().run.prepared_input();
            input.programs.iter().map(|(key, program)| serde_json::json!({
                "asset":key.asset,"pinned":key.pinned,
                "code_source":program.definition_source.map(crate::automation::debug_output::definition),
                "endpoint_source":crate::run_compile::frozen_reference(&input.frozen,key.asset,key.pinned)
                    .ok().map(crate::automation::debug_output::resource),
                "fingerprint":input.frozen.assets[key].fingerprint,
            })).collect::<Vec<_>>()
        };
        let metadata = serde_json::json!({
            "phase": "P5", "kind": kind.label(), "expected_output": "42",
            "project": directory.path().join(format!("p5-{}.cell", kind.label())),
            "user_state": directory.path().join("user-state"),
            "project_id": ids.project, "caller": ids.caller, "child": ids.child, "leaf": ids.leaf,
            "caller_definition": ids.caller_definition, "child_definition": ids.child_definition,
            "main": ids.main, "body": ids.body, "call": ids.call,
            "body_stop": ids.body_stop, "host_create": ids.host_create,
            "sources": documents(&app, &ids).iter().map(|document| serde_json::json!({
                "asset": document.asset, "saved_revision": document.saved_revision,
                "fingerprint": db::BlobId::for_bytes(&document.document.bytes),
            })).collect::<Vec<_>>(),
            "frozen_sources":frozen_sources,"run_prepared":true,
            "runtime_execution_performed":false,"native_acceptance_performed":false,
        });
        std::fs::write(
            directory.path().join("fixture.json"),
            serde_json::to_vec_pretty(&metadata).unwrap(),
        )
        .unwrap();
        eprintln!(
            "P5_QA kind={} project={} user_state={} ids={ids:?}",
            kind.label(),
            directory
                .path()
                .join(format!("p5-{}.cell", kind.label()))
                .display(),
            directory.path().join("user-state").display()
        );
        drop(app);
        let _retained = directory.keep();
    }
}

fn p5_caption_runtime_proof(app: &CellEditor) -> String {
    let shared = app.application_run_ui.shared.borrow();
    let run = &shared.as_ref().unwrap().run;
    let lease = run.session().debug_selection().unwrap();
    format!(
        "{:?}\n{:?}\n{:?}\n{:?}\n{:?}",
        run.observe(),
        run.session()
            .debug_targets(run.session().limits().tasks)
            .unwrap(),
        run.session()
            .debug_frames(&lease, DebugSnapshotLimits::default())
            .unwrap(),
        run.session().debug_trace(&lease, 128, 32 * 1024).unwrap(),
        run.session().observe_public_calls(),
    )
}

#[test]
fn p5_current_format_public_pin_captions_and_cached_watch_are_read_only() {
    for kind in [FixtureKind::Function, FixtureKind::Task] {
        let Fixture {
            directory: _directory,
            mut app,
            ids,
        } = fixture(kind);
        let before = documents(&app, &ids);
        let history = app.project_controller.history_state_for_test();
        breakpoint(&mut app, &ids, ids.caller, ids.main, ids.print);
        pause_at_call(&mut app, &ids);
        let runtime_before = p5_caption_runtime_proof(&app);
        let model = app.debug_inspection_model();
        let argument = "P5 public call · 输入 argument : Number";
        let result = "P5 public call · 输出 result : Number";
        assert!(
            model.pin_choices.iter().any(|label| label == argument),
            "{kind:?}: {model:?}"
        );
        let index = model
            .pin_choices
            .iter()
            .position(|label| label == result)
            .unwrap_or_else(|| panic!("{kind:?}: missing exact result caption: {model:?}"));
        assert!(
            model
                .pin_choices
                .iter()
                .all(|label| !label.contains("bpport:")),
            "{model:?}"
        );
        for intent in [
            DebuggerIntent::SelectWatchPin(index),
            DebuggerIntent::AddWatch,
            DebuggerIntent::SelectWatch(0),
        ] {
            app.execute_debug_inspection_intent(intent)
                .unwrap()
                .unwrap();
        }
        let watched = app.debug_inspection_model();
        assert_eq!(watched.watches.len(), 1);
        assert!(
            watched.watches[0].starts_with("P5 public call.result = ")
                && watched.watch_detail.contains("\n帧 "),
            "{watched:?}"
        );
        assert!(!watched.watch_detail.contains("bpport:"), "{watched:?}");
        assert_eq!(p5_caption_runtime_proof(&app), runtime_before);
        assert_eq!(documents(&app, &ids), before);
        assert_eq!(app.project_controller.history_state_for_test(), history);

        // The low-level watch intents above deliberately exercise the readonly
        // model without rendering. Their changed choices retire the old GUI
        // projection; a queued action from those Widgets must remain rejected.
        assert!(app.debugger_ui.inspection.retire_widgets);
        let retired = app
            .debugger_ui
            .template_output_mut()
            .unwrap()
            .id("debug-watch-add")
            .unwrap();
        assert!(
            !app.handle_debugger_action(&eui::UiAction::new(retired, eui::UiActionKind::Activated))
        );
        assert_eq!(p5_caption_runtime_proof(&app), runtime_before);
        // Present the official retained projection before sending a new GUI
        // action. Synchronization may rebuild Widgets, but cannot advance code.
        app.sync_runtime_debugger();
        assert!(!app.debugger_ui.inspection.retire_widgets);
        assert_eq!(p5_caption_runtime_proof(&app), runtime_before);
        assert_eq!(documents(&app, &ids), before);
        assert_eq!(app.project_controller.history_state_for_test(), history);
        match kind {
            FixtureKind::Function => advance(&mut app, DebugCommand::StepOver),
            FixtureKind::Task => {
                advance(&mut app, DebugCommand::Continue);
                // Establish the real async Delay deadline before advancing time.
                for _ in 0..32 {
                    tick(&mut app, Duration::ZERO);
                }
                tick(&mut app, WAIT);
                for _ in 0..128 {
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
                    tick(&mut app, Duration::ZERO);
                }
                app.poll_runtime_debugger();
            }
            FixtureKind::NestedFunction => unreachable!(),
        }
        let returned = paused(&app);
        let output_source = {
            let shared = app.application_run_ui.shared.borrow();
            let session = shared.as_ref().unwrap().run.session();
            let frames = session
                .debug_frames(&returned, DebugSnapshotLimits::default())
                .unwrap();
            assert_eq!(frames.pause.cursor.source.node, Some(ids.print));
            let pin = session
                .debug_pin_sites(returned.scope.instance)
                .unwrap()
                .into_iter()
                .find(|pin| pin.source.node == Some(ids.call) && !pin.input)
                .expect("actual public result Pin source");
            let cached = session
                .debug_watch(
                    &cell_runtime::DebugFrameLease {
                        task: returned.clone(),
                        frame: frames.frames[0].frame,
                    },
                    &pin.source,
                    DebugSnapshotLimits::default(),
                )
                .unwrap();
            assert_eq!(cached.state, ::blueprint::DebugPinState::Cached);
            assert_eq!(cached.value, Some(::blueprint::Value::Float(42.)));
            pin.source
        };
        let runtime_returned = p5_caption_runtime_proof(&app);
        for _ in 0..4 {
            let watched = app.debug_inspection_model();
            assert!(
                watched.pin_choices.iter().any(|label| label == result),
                "{watched:?}"
            );
            assert!(
                watched.watches[0].starts_with("P5 public call.result = ")
                    && watched.watch_detail.contains("\n帧 "),
                "{watched:?}"
            );
            assert!(watched.watches[0].ends_with("42 · 已缓存"), "{watched:?}");
            assert!(
                watched.watch_detail.contains("P5 public call.result"),
                "{watched:?}"
            );
            assert!(
                watched.watch_detail.ends_with("Number · 已缓存 · 42"),
                "{watched:?}"
            );
            assert!(
                watched
                    .pin_choices
                    .iter()
                    .chain(&watched.watches)
                    .all(|label| !label.contains("bpport:"))
            );
        }
        assert_eq!(p5_caption_runtime_proof(&app), runtime_returned);
        assert_eq!(documents(&app, &ids), before);
        assert_eq!(app.project_controller.history_state_for_test(), history);
        assert_eq!(output_source.owner.definition, ids.caller_definition);
        eprintln!(
            "P5_PUBLIC_CAPTIONS kind={kind:?} argument={argument} result={result} watch=Cached42 readonly_author_tick=true"
        );
    }
}

#[test]
fn p5_frozen_public_pin_names_isolate_colliding_local_and_foreign_ports() {
    use super::debug_inspection::SourceNames;
    let Fixture {
        directory: _directory,
        app,
        ids,
    } = fixture(FixtureKind::Function);
    let before = documents(&app, &ids);
    let caller = decode_program(&before[0].document.bytes).unwrap();
    let mut definition = caller.attachment.inline_definition().unwrap().clone();
    let import = definition.imports[0].clone();
    let input = import.signature.inputs[0].id;
    let output = import.signature.outputs[0].id;
    // Naming-only frozen metadata adversary: the same UUID belongs to distinct
    // local/foreign declarations. This never changes the Project author state.
    let child = decode_program(&before[1].document.bytes).unwrap();
    let mut local = child.attachment.inline_definition().unwrap().interfaces[0].clone();
    local.inputs[0].name = "local_argument".into();
    local.outputs[0].name = "local_result".into();
    definition.interfaces.push(local);
    let mut second = import.clone();
    second.id = SystemIdGenerator.generate();
    second.signature.qualified.owner_asset = ids.leaf.into_raw();
    second.signature.qualified.definition = SystemIdGenerator.generate();
    second.signature.inputs[0].name = "other_argument".into();
    second.signature.outputs[0].name = "other_result".into();
    let other_node: NodeId = SystemIdGenerator.generate();
    let mut other = definition
        .graph(ids.main)
        .unwrap()
        .nodes
        .iter()
        .find(|node| node.id == ids.call)
        .unwrap()
        .clone();
    other.id = other_node;
    other.property = NodeProperty::PublicInterface(PublicInterfaceProperty {
        import: Some(second.id),
        event: None,
    });
    definition
        .graphs
        .iter_mut()
        .find(|graph| graph.id == ids.main)
        .unwrap()
        .data
        .nodes
        .push(other);
    definition.imports.push(second);
    let names = SourceNames::from_definition(definition);
    let mut source = ::blueprint::SourceLocation {
        owner: ::blueprint::SourceOwner {
            project: ids.project.into_raw(),
            resource: ids.caller.into_raw(),
            definition: ids.caller_definition,
        },
        graph: ids.main,
        node: Some(ids.call),
        pin: None,
        port: Some(input),
    };
    assert_eq!(names.pin_name(&source, &input.to_string()), "argument");
    assert_eq!(
        names.temporary_name(&input.to_string(), Some(&source)),
        "argument"
    );
    source.port = Some(output);
    assert_eq!(names.pin_name(&source, &output.to_string()), "result");
    assert_eq!(
        names.temporary_name(&format!("output.{output}"), Some(&source)),
        "output.result"
    );
    source.port = None;
    assert_eq!(names.pin_name(&source, &output.to_string()), "result");
    source.node = Some(other_node);
    assert_eq!(names.pin_name(&source, &output.to_string()), "other_result");
    assert_eq!(
        names.temporary_name(&input.to_string(), Some(&source)),
        "other_argument"
    );
    source.node = None;
    assert_eq!(names.pin_name(&source, &output.to_string()), "local_result");
    assert_eq!(
        names.temporary_name(&input.to_string(), None),
        "local_argument"
    );
    source.owner.definition = SystemIdGenerator.generate();
    assert!(
        names
            .pin_name(&source, &output.to_string())
            .starts_with("端口 ")
    );
    assert_eq!(
        names.temporary_name("output.ordinary", Some(&source)),
        "output.ordinary"
    );
    assert_eq!(names.pin_name(&source, "target"), "target");
    assert_eq!(documents(&app, &ids), before);
}
