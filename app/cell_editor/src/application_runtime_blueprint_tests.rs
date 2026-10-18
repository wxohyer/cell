//! Integration regressions for pure Blueprint lifecycle installation and public calls.
//! Fixtures use the production current codec/compiler, frozen closure and Composite Host.
use super::tests::{bind, edge, handler, host_node, node};
use super::*;
use crate::{application_run::ApplicationRun, run_compile::prepare_run, run_input::*};
use blueprint_editor::NodeId as AuthorNodeId;
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectDomainAssetReference, ProjectRevision};
use cell_runtime::RunState as RuntimeRunState;
use std::time::Duration;

type Ids = SequenceIdGenerator;
struct Lab {
    input: Arc<PreparedRunInput>,
    child: FrozenAssetKey,
    grand: FrozenAssetKey,
    handles: [VariableId; 2],
    results: [VariableId; 2],
    counter: VariableId,
    property_import: ImportId,
    init: ExportId,
    start: ExportId,
    call_tasks: [ExportId; 2],
    close: ExportId,
    bytes: BTreeMap<FrozenAssetKey, Arc<Vec<u8>>>,
}
fn graph(def: &mut BlueprintDefinition, ids: &mut Ids, name: &str) -> GraphId {
    let id = ids.generate();
    def.graphs.push(GraphDefinition {
        id,
        name: name.into(),
        locals: vec![],
        data: GraphData::default(),
    });
    id
}
fn variable(def: &mut BlueprintDefinition, ids: &mut Ids, name: &str, ty: PinType) -> VariableId {
    let id = ids.generate();
    def.variables.push(VariableDeclaration {
        id,
        name: name.into(),
        data_type: ty,
        default: if ty == PinType::Handle {
            AuthorValue::None
        } else {
            AuthorValue::Number(0.)
        },
    });
    id
}
fn log_handler(def: &mut BlueprintDefinition, ids: &mut Ids, event: &str, text: &str) {
    let (g, entry) = handler(def, ids, event, None);
    let print = node(
        def,
        ids,
        g,
        NodeTemplate::PrintString,
        NodeProperty::PrintString(PrintStringProperty {
            text: text.into(),
            ..Default::default()
        }),
    );
    edge(def, g, entry, "then", print, "exec");
}
fn task(
    def: &mut BlueprintDefinition,
    ids: &mut Ids,
    name: &str,
) -> (GraphId, ExportId, AuthorNodeId, AuthorNodeId) {
    let g = graph(def, ids, name);
    let export = ids.generate();
    def.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: export,
        name: name.into(),
        kind: InterfaceKind::Task,
        inputs: vec![],
        outputs: vec![],
        graph: Some(g),
        variable: None,
        event: None,
    });
    let entry = node(def, ids, g, NodeTemplate::BeginPlay, NodeProperty::None);
    let ret = node(
        def,
        ids,
        g,
        NodeTemplate::Return,
        NodeProperty::Export(Some(export)),
    );
    (g, export, entry, ret)
}
fn get(def: &mut BlueprintDefinition, ids: &mut Ids, g: GraphId, var: VariableId) -> AuthorNodeId {
    node(
        def,
        ids,
        g,
        NodeTemplate::GetVariable,
        NodeProperty::Variable(Some(var)),
    )
}
fn set(def: &mut BlueprintDefinition, ids: &mut Ids, g: GraphId, var: VariableId) -> AuthorNodeId {
    node(
        def,
        ids,
        g,
        NodeTemplate::SetVariable,
        NodeProperty::Variable(Some(var)),
    )
}
fn number(def: &mut BlueprintDefinition, ids: &mut Ids, g: GraphId, value: f64) -> AuthorNodeId {
    node(def, ids, g, NodeTemplate::Float, NodeProperty::Float(value))
}
fn imported(
    def: &mut BlueprintDefinition,
    ids: &mut Ids,
    binding: BindingId,
    project: db::ProjectId,
    asset: db::AssetId,
    target: &BlueprintDefinition,
    export: ExportId,
) -> ImportId {
    let id = ids.generate();
    let signature = crate::run_compile::test_support::public_signature(
        target,
        QualifiedInterface {
            project: project.into_raw(),
            owner_asset: asset.into_raw(),
            definition: target.id,
            export,
        },
    )
    .unwrap();
    def.imports.push(InterfaceImport {
        id,
        name: signature.qualified.export.to_string(),
        binding,
        signature,
    });
    id
}
fn resource(asset: db::AssetId) -> ProjectDomainAssetReference {
    ProjectDomainAssetReference {
        asset,
        expected_kind: Some(db::AssetKind::Blueprint),
        pinned_revision: None,
    }
}
fn encoded(
    def: BlueprintDefinition,
    ids: &mut Ids,
    resources: BTreeMap<BindingId, ProjectDomainAssetReference>,
) -> Vec<u8> {
    let main_graph = def.main_event_graph.unwrap();
    encode_program(&BlueprintProgramDocument::new(
        BehaviorAttachment::from_inline(
            ids.generate(),
            EmbeddedBehavior {
                definition: def,
                slot: BehaviorSlot {
                    resources,
                    ..Default::default()
                },
            },
        ),
        main_graph,
    ))
    .unwrap()
}
fn lab(with_grandchild: bool) -> Lab {
    let mut ids = Ids::new(96_400_000);
    let project = ids.generate();
    let root_asset = ids.generate();
    let child_asset = ids.generate();
    let grand_asset = ids.generate();
    let mut grand = BlueprintDefinition::new(ids.generate());
    log_handler(&mut grand, &mut ids, "blueprint.ready", "GRAND_READY");
    log_handler(&mut grand, &mut ids, "blueprint.closed", "GRAND_CLOSED");
    let grand_bytes = encoded(grand, &mut ids, Default::default());

    let mut child = BlueprintDefinition::new(ids.generate());
    let counter = variable(&mut child, &mut ids, "Counter", PinType::Number);
    let prop = ids.generate();
    let prop_in = ids.generate();
    let prop_out = ids.generate();
    child.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: prop,
        name: "Counter".into(),
        kind: InterfaceKind::Property,
        inputs: vec![PortDeclaration {
            id: prop_in,
            name: "value".into(),
            data_type: PinType::Number,
        }],
        outputs: vec![PortDeclaration {
            id: prop_out,
            name: "value".into(),
            data_type: PinType::Number,
        }],
        graph: None,
        variable: Some(counter),
        event: None,
    });
    let (g, ready) = handler(&mut child, &mut ids, "blueprint.ready", None);
    let current = get(&mut child, &mut ids, g, counter);
    let one = number(&mut child, &mut ids, g, 1.);
    let add = node(
        &mut child,
        &mut ids,
        g,
        NodeTemplate::Add,
        NodeProperty::None,
    );
    let write = set(&mut child, &mut ids, g, counter);
    edge(&mut child, g, current, "out", add, "a");
    edge(&mut child, g, one, "out", add, "b");
    edge(&mut child, g, add, "result", write, "value");
    edge(&mut child, g, ready, "then", write, "exec");
    let mut previous = (write, "then");
    let mut child_resources = BTreeMap::new();
    if with_grandchild {
        let binding = bind(&mut child, &mut ids, "Grand", BindingKind::Resource);
        child_resources.insert(binding, resource(grand_asset));
        let read = node(
            &mut child,
            &mut ids,
            g,
            NodeTemplate::GetBinding,
            NodeProperty::Binding(Some(binding)),
        );
        let create = host_node(&mut child, &mut ids, g, HostOperation::BlueprintCreate);
        let start = host_node(&mut child, &mut ids, g, HostOperation::BlueprintStart);
        edge(&mut child, g, read, "out", create, "resource");
        edge(&mut child, g, previous.0, previous.1, create, "exec");
        edge(&mut child, g, create, "completed", start, "exec");
        edge(&mut child, g, create, "instance", start, "instance");
        previous = (start, "then");
    }
    let ready_log = node(
        &mut child,
        &mut ids,
        g,
        NodeTemplate::PrintString,
        NodeProperty::PrintString(PrintStringProperty {
            text: "CHILD_READY".into(),
            ..Default::default()
        }),
    );
    edge(&mut child, g, previous.0, previous.1, ready_log, "exec");
    log_handler(&mut child, &mut ids, "blueprint.closed", "CHILD_CLOSED");
    let task_g = graph(&mut child, &mut ids, "AddAfter");
    let task_export = ids.generate();
    let amount = ids.generate();
    let total = ids.generate();
    child.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: task_export,
        name: "AddAfter".into(),
        kind: InterfaceKind::Task,
        inputs: vec![PortDeclaration {
            id: amount,
            name: "amount".into(),
            data_type: PinType::Number,
        }],
        outputs: vec![PortDeclaration {
            id: total,
            name: "total".into(),
            data_type: PinType::Number,
        }],
        graph: Some(task_g),
        variable: None,
        event: None,
    });
    let entry = node(
        &mut child,
        &mut ids,
        task_g,
        NodeTemplate::BeginPlay,
        NodeProperty::None,
    );
    let wait = node(
        &mut child,
        &mut ids,
        task_g,
        NodeTemplate::Delay,
        NodeProperty::Duration(0.1),
    );
    let parameter = node(
        &mut child,
        &mut ids,
        task_g,
        NodeTemplate::EventParameter,
        NodeProperty::Parameter(Some(amount)),
    );
    let old = get(&mut child, &mut ids, task_g, counter);
    let sum = node(
        &mut child,
        &mut ids,
        task_g,
        NodeTemplate::Add,
        NodeProperty::None,
    );
    let store = set(&mut child, &mut ids, task_g, counter);
    let result = get(&mut child, &mut ids, task_g, counter);
    let ret = node(
        &mut child,
        &mut ids,
        task_g,
        NodeTemplate::Return,
        NodeProperty::Export(Some(task_export)),
    );
    edge(&mut child, task_g, entry, "then", wait, "exec");
    edge(&mut child, task_g, wait, "completed", store, "exec");
    edge(&mut child, task_g, store, "then", ret, "exec");
    edge(&mut child, task_g, parameter, "out", sum, "a");
    edge(&mut child, task_g, old, "out", sum, "b");
    edge(&mut child, task_g, sum, "result", store, "value");
    edge(&mut child, task_g, result, "out", ret, &total.to_string());

    let mut root = BlueprintDefinition::new(ids.generate());
    let binding = bind(&mut root, &mut ids, "Child", BindingKind::Resource);
    let property_import = imported(
        &mut root,
        &mut ids,
        binding,
        project,
        child_asset,
        &child,
        prop,
    );
    let task_import = imported(
        &mut root,
        &mut ids,
        binding,
        project,
        child_asset,
        &child,
        task_export,
    );
    let handles = [
        variable(&mut root, &mut ids, "ChildA", PinType::Handle),
        variable(&mut root, &mut ids, "ChildB", PinType::Handle),
    ];
    let results = [
        variable(&mut root, &mut ids, "ResultA", PinType::Number),
        variable(&mut root, &mut ids, "ResultB", PinType::Number),
    ];
    for handle in handles {
        let (g, entry) = handler(&mut root, &mut ids, "blueprint.ready", None);
        let read = node(
            &mut root,
            &mut ids,
            g,
            NodeTemplate::GetBinding,
            NodeProperty::Binding(Some(binding)),
        );
        let create = host_node(&mut root, &mut ids, g, HostOperation::BlueprintCreate);
        let save = set(&mut root, &mut ids, g, handle);
        let hold = node(
            &mut root,
            &mut ids,
            g,
            NodeTemplate::Delay,
            NodeProperty::Duration(1_000_000.),
        );
        edge(&mut root, g, entry, "then", create, "exec");
        edge(&mut root, g, read, "out", create, "resource");
        edge(&mut root, g, create, "instance", save, "value");
        edge(&mut root, g, create, "completed", save, "exec");
        edge(&mut root, g, save, "then", hold, "exec");
    }
    let (g, init, entry, ret) = task(&mut root, &mut ids, "Initialize");
    let mut previous = (entry, "then");
    for (handle, value) in handles.into_iter().zip([10., 20.]) {
        let target = get(&mut root, &mut ids, g, handle);
        let value = number(&mut root, &mut ids, g, value);
        let setter = node(
            &mut root,
            &mut ids,
            g,
            NodeTemplate::SetPublicProperty,
            NodeProperty::PublicInterface(PublicInterfaceProperty {
                import: Some(property_import),
                event: None,
            }),
        );
        edge(&mut root, g, previous.0, previous.1, setter, "exec");
        edge(&mut root, g, target, "out", setter, "target");
        edge(&mut root, g, value, "out", setter, &prop_in.to_string());
        previous = (setter, "completed");
    }
    edge(&mut root, g, previous.0, previous.1, ret, "exec");
    let (g, start, entry, ret) = task(&mut root, &mut ids, "StartChildren");
    let mut previous = (entry, "then");
    for handle in handles {
        let target = get(&mut root, &mut ids, g, handle);
        let start = host_node(&mut root, &mut ids, g, HostOperation::BlueprintStart);
        edge(&mut root, g, previous.0, previous.1, start, "exec");
        edge(&mut root, g, target, "out", start, "instance");
        previous = (start, "then");
    }
    edge(&mut root, g, previous.0, previous.1, ret, "exec");
    let mut call_tasks = Vec::new();
    for (i, delta) in [2., 4.].into_iter().enumerate() {
        let (g, export, entry, ret) = task(&mut root, &mut ids, &format!("Call{i}"));
        call_tasks.push(export);
        let target = get(&mut root, &mut ids, g, handles[i]);
        let value = number(&mut root, &mut ids, g, delta);
        let call = node(
            &mut root,
            &mut ids,
            g,
            NodeTemplate::PublicCall,
            NodeProperty::PublicInterface(PublicInterfaceProperty {
                import: Some(task_import),
                event: None,
            }),
        );
        let store = set(&mut root, &mut ids, g, results[i]);
        edge(&mut root, g, entry, "then", call, "exec");
        edge(&mut root, g, target, "out", call, "target");
        edge(&mut root, g, value, "out", call, &amount.to_string());
        edge(&mut root, g, call, "completed", store, "exec");
        edge(&mut root, g, call, &total.to_string(), store, "value");
        edge(&mut root, g, store, "then", ret, "exec");
    }
    let (g, close, entry, ret) = task(&mut root, &mut ids, "CloseA");
    let target = get(&mut root, &mut ids, g, handles[0]);
    let close_node = host_node(&mut root, &mut ids, g, HostOperation::BlueprintClose);
    edge(&mut root, g, entry, "then", close_node, "exec");
    edge(&mut root, g, target, "out", close_node, "instance");
    edge(&mut root, g, close_node, "then", ret, "exec");
    let root_bytes = encoded(
        root,
        &mut ids,
        BTreeMap::from([(binding, resource(child_asset))]),
    );
    let child_bytes = encoded(child, &mut ids, child_resources);
    let mut assets = BTreeMap::new();
    for (asset, path, bytes) in [
        (root_asset, "Root.bp", root_bytes),
        (child_asset, "Child.bp", child_bytes),
        (grand_asset, "Grand.bp", grand_bytes),
    ] {
        let key = FrozenAssetKey {
            asset,
            pinned: None,
        };
        assets.insert(
            key,
            FrozenRunAsset {
                key,
                path: db::AssetPath::new(path).unwrap(),
                kind: db::AssetKind::Blueprint,
                domain: "cell.blueprint".into(),
                saved_revision: None,
                author_revision: Some(3),
                dirty: true,
                fingerprint: db::BlobId::for_bytes(&bytes),
                bytes: Arc::new(bytes),
                references: vec![],
                blobs: Default::default(),
            },
        );
    }
    let root = FrozenAssetKey {
        asset: root_asset,
        pinned: None,
    };
    let bytes = assets.iter().map(|(k, a)| (*k, a.bytes.clone())).collect();
    let frozen = Arc::new(FrozenRunInput {
        project,
        project_revision: ProjectRevision::new(7),
        root,
        policy: RunReadPolicy::ConfirmedAuthor,
        fingerprint: assets[&root].fingerprint,
        floating: assets.keys().map(|k| (k.asset, *k)).collect(),
        assets,
        payload_bytes_limit: 64 * 1024 * 1024,
        author_cursor: None,
    });
    let input = Arc::new(prepare_run(frozen, &builtin_operation_specs()).unwrap());
    Lab {
        input,
        child: FrozenAssetKey {
            asset: child_asset,
            pinned: None,
        },
        grand: FrozenAssetKey {
            asset: grand_asset,
            pinned: None,
        },
        handles,
        results,
        counter,
        property_import,
        init,
        start,
        call_tasks: call_tasks.try_into().unwrap(),
        close,
        bytes,
    }
}
fn running(lab: &Lab) -> (ApplicationRun, ApplicationRuntimeHost) {
    let ui = RuntimeUiHost::new(
        lab.input.clone(),
        eui::WidgetFactoryRegistry::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host = ApplicationRuntimeHost::new(lab.input.clone(), ui).unwrap();
    let run = ApplicationRun::start(lab.input.clone(), &mut host).unwrap();
    (run, host)
}
fn drain(run: &mut ApplicationRun, host: &mut ApplicationRuntimeHost) {
    for _ in 0..64 {
        run.tick(Duration::ZERO, host).unwrap();
        host.pump(run.session_mut()).unwrap();
        if run.observe().ready_items == 0
            && run.observe().queued_events == 0
            && host.pending_len() == 0
        {
            return;
        }
    }
    panic!("ready work did not drain: {:?}", run.observe());
}
fn invoke(run: &mut ApplicationRun, host: &mut ApplicationRuntimeHost, entry: ExportId) {
    let instance = run.root_instance().unwrap();
    run.session_mut()
        .start(instance, EntryKey::Task(entry), Default::default())
        .unwrap();
    drain(run, host);
}
fn children(lab: &Lab, run: &ApplicationRun) -> [OwnerHandle; 2] {
    lab.handles.map(|var| {
        match run
            .session()
            .variable(run.root_instance().unwrap(), var)
            .unwrap()
        {
            Value::Handle(RuntimeHandle::Owner(owner)) => owner,
            other => panic!("expected child owner: {other:?}"),
        }
    })
}
fn intact(lab: &Lab) {
    for (key, bytes) in &lab.bytes {
        assert_eq!(&*lab.input.frozen.assets[key].bytes, &**bytes);
        assert!(lab.input.frozen.assets[key].dirty);
        assert_eq!(lab.input.frozen.assets[key].author_revision, Some(3));
    }
    assert_eq!(lab.input.frozen.project_revision, ProjectRevision::new(7));
}
fn command_scope(run: &ApplicationRun) -> InvocationScope {
    let mut ids = cell_id::SystemIdGenerator;
    let instance = run.root_instance().unwrap();
    InvocationScope {
        run: instance.owner.run,
        owner: instance.owner,
        instance,
        invocation: ids.generate(),
        task: ids.generate(),
    }
}
fn lifecycle(
    host: &mut ApplicationRuntimeHost,
    scope: InvocationScope,
    operation: HostOperation,
    owner: OwnerHandle,
) -> Result<HostValues, String> {
    let call = EffectCallId {
        frame: cell_id::SystemIdGenerator.generate(),
        invocation: scope.invocation,
        node: "test-blueprint-lifecycle".into(),
        ordinal: 1,
    };
    host.command(
        &scope,
        &call,
        operation,
        HostValues::from([(
            "instance".into(),
            Value::Handle(RuntimeHandle::Owner(owner)),
        )]),
    )
}
#[test]
fn blueprint_two_instances_initialize_before_ready_and_isolate_public_tasks() {
    let lab = lab(false);
    let (mut run, mut host) = running(&lab);
    let root_instance = run.root_instance().unwrap();
    drain(&mut run, &mut host);
    let [a, b] = children(&lab, &run);
    assert_ne!(a, b);
    assert_eq!(run.observe().owners, 3);
    for owner in [a, b] {
        assert_eq!(
            run.session()
                .observe_owners()
                .into_iter()
                .find(|r| r.handle == owner)
                .unwrap()
                .state,
            cell_runtime::OwnerState::Preparing
        );
        assert!(
            run.session_mut()
                .resolve_public_endpoint(
                    root_instance,
                    lab.property_import,
                    RuntimeHandle::Owner(owner)
                )
                .is_err()
        );
    }
    invoke(&mut run, &mut host, lab.init);
    for (owner, value) in [(a, 10.), (b, 20.)] {
        let instance = host
            .blueprint_child_for_test(owner)
            .unwrap()
            .instance
            .unwrap();
        assert_eq!(
            run.session().variable(instance, lab.counter).unwrap(),
            Value::Float(value)
        );
    }
    invoke(&mut run, &mut host, lab.start);
    for (owner, value) in [(a, 11.), (b, 21.)] {
        let lease = run
            .session_mut()
            .resolve_public_endpoint(
                root_instance,
                lab.property_import,
                RuntimeHandle::Owner(owner),
            )
            .unwrap();
        assert_eq!(
            run.session_mut().get_public_property(&lease).unwrap(),
            Value::Float(value)
        );
    }
    let scope = command_scope(&run);
    assert!(
        lifecycle(&mut host, scope, HostOperation::BlueprintStart, a).is_err(),
        "startup cannot execute twice"
    );
    let ready = host
        .take_outputs()
        .into_iter()
        .filter(|m| m.channel == RuntimeMessageChannel::Console && m.text == "CHILD_READY")
        .count();
    assert_eq!(ready, 2);
    invoke(&mut run, &mut host, lab.call_tasks[0]);
    invoke(&mut run, &mut host, lab.call_tasks[1]);
    assert_eq!(
        run.session()
            .variable(run.root_instance().unwrap(), lab.results[0])
            .unwrap(),
        Value::Float(0.)
    );
    run.tick(Duration::from_millis(200), &mut host).unwrap();
    host.pump(run.session_mut()).unwrap();
    drain(&mut run, &mut host);
    for (index, owner, value) in [(0, a, 13.), (1, b, 25.)] {
        assert_eq!(
            run.session()
                .variable(run.root_instance().unwrap(), lab.results[index])
                .unwrap(),
            Value::Float(value)
        );
        let lease = run
            .session_mut()
            .resolve_public_endpoint(
                root_instance,
                lab.property_import,
                RuntimeHandle::Owner(owner),
            )
            .unwrap();
        assert_eq!(
            run.session_mut().get_public_property(&lease).unwrap(),
            Value::Float(value)
        );
    }
    assert_eq!(run.observe().faulted_instances, 0);
    assert!(run.observe().diagnostics.is_empty());
    intact(&lab);
    run.stop(&mut host);
    assert_eq!(run.observe().owners, 0);
    assert!(host.blueprint_child_count_for_test() == 0);
    assert_eq!(host.pending_len(), 0);
}
#[test]
fn blueprint_close_retires_grandchildren_first_keeps_other_instance_and_exact_output_source() {
    let lab = lab(true);
    let (mut run, mut host) = running(&lab);
    let root_instance = run.root_instance().unwrap();
    drain(&mut run, &mut host);
    invoke(&mut run, &mut host, lab.init);
    invoke(&mut run, &mut host, lab.start);
    let [a, b] = children(&lab, &run);
    let owners = run.session().observe_owners();
    let ga = owners.iter().find(|r| r.parent == Some(a)).unwrap().handle;
    let gb = owners.iter().find(|r| r.parent == Some(b)).unwrap().handle;
    assert_eq!(owners.len(), 5);
    host.take_outputs();
    invoke(&mut run, &mut host, lab.close);
    let output = host
        .take_outputs()
        .into_iter()
        .filter(|m| m.channel == RuntimeMessageChannel::Console)
        .collect::<Vec<_>>();
    assert_eq!(
        output.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
        vec!["GRAND_CLOSED", "CHILD_CLOSED"]
    );
    for (m, owner, key) in [(&output[0], ga, lab.grand), (&output[1], a, lab.child)] {
        assert_eq!(m.scope.owner, owner);
        assert_eq!(m.origin.asset, Some(key.asset));
        assert_eq!(
            m.origin.origin,
            crate::output_service::OutputOrigin::Blueprint
        );
        assert_eq!(m.source.owner.resource, key.asset.into_raw());
    }
    for owner in [a, ga] {
        assert!(
            run.session()
                .validate_handle(RuntimeHandle::Owner(owner))
                .is_err()
        );
        assert!(!host.blueprint_child_for_test(owner).is_some());
    }
    for owner in [b, gb] {
        run.session()
            .validate_handle(RuntimeHandle::Owner(owner))
            .unwrap();
    }
    assert!(
        run.session_mut()
            .resolve_public_endpoint(root_instance, lab.property_import, RuntimeHandle::Owner(a))
            .is_err()
    );
    invoke(&mut run, &mut host, lab.call_tasks[1]);
    run.tick(Duration::from_millis(200), &mut host).unwrap();
    host.pump(run.session_mut()).unwrap();
    drain(&mut run, &mut host);
    assert_eq!(
        run.session()
            .variable(run.root_instance().unwrap(), lab.results[1])
            .unwrap(),
        Value::Float(25.)
    );
    assert_eq!(run.observe().faulted_instances, 0);
    intact(&lab);
    run.stop(&mut host);
    let rest = host
        .take_outputs()
        .into_iter()
        .filter(|m| m.channel == RuntimeMessageChannel::Console)
        .collect::<Vec<_>>();
    assert_eq!(
        rest.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
        vec!["GRAND_CLOSED", "CHILD_CLOSED"]
    );
    assert_eq!(run.observe().owners, 0);
    assert_eq!(run.observe().instances, 0);
    assert_eq!(host.pending_len(), 0);
    assert!(host.blueprint_child_count_for_test() == 0);
}
#[test]
fn blueprint_pending_create_waits_while_paused_and_stop_cancels_without_residual_instances() {
    let lab = lab(false);
    let (mut run, mut host) = running(&lab);
    run.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(host.blueprint_pending_count_for_test(), 2);
    run.pause().unwrap();
    let time = run.observe().active_time;
    host.pump(run.session_mut()).unwrap();
    run.tick(Duration::from_secs(99), &mut host).unwrap();
    assert_eq!(host.blueprint_pending_count_for_test(), 2);
    assert!(host.blueprint_child_count_for_test() == 0);
    assert_eq!(run.observe().owners, 1);
    assert_eq!(run.observe().active_time, time);
    run.stop(&mut host);
    host.pump(run.session_mut()).unwrap();
    assert_eq!(run.observe().owners, 0);
    assert_eq!(run.observe().instances, 0);
    assert_eq!(run.observe().tasks, 0);
    assert_eq!(host.pending_len(), 0);
    assert!(host.blueprint_child_count_for_test() == 0);
    assert!(
        host.take_outputs().is_empty(),
        "Preparing candidates never receive closed handlers"
    );
    intact(&lab);
}
#[test]
fn blueprint_paused_start_is_deferred_but_accepted_close_drains_without_advancing_time() {
    let lab = lab(false);
    let (mut run, mut host) = running(&lab);
    drain(&mut run, &mut host);
    invoke(&mut run, &mut host, lab.init);
    let [a, b] = children(&lab, &run);
    let scope = command_scope(&run);
    lifecycle(&mut host, scope, HostOperation::BlueprintStart, a).unwrap();
    run.pause().unwrap();
    let time = run.observe().active_time;
    host.pump(run.session_mut()).unwrap();
    assert_eq!(host.blueprint_pending_count_for_test(), 1);
    assert!(!host.blueprint_child_for_test(a).unwrap().started);
    assert_eq!(run.observe().active_time, time);
    run.resume().unwrap();
    host.pump(run.session_mut()).unwrap();
    drain(&mut run, &mut host);
    assert!(host.blueprint_child_for_test(a).unwrap().started);
    assert!(!host.blueprint_child_for_test(b).unwrap().started);
    let scope = command_scope(&run);
    lifecycle(&mut host, scope, HostOperation::BlueprintClose, a).unwrap();
    run.pause().unwrap();
    let time = run.observe().active_time;
    host.pump(run.session_mut()).unwrap();
    assert_eq!(run.observe().active_time, time);
    assert_eq!(run.observe().state, RuntimeRunState::Paused);
    assert!(
        run.session()
            .validate_handle(RuntimeHandle::Owner(a))
            .is_err()
    );
    run.session()
        .validate_handle(RuntimeHandle::Owner(b))
        .unwrap();
    assert_eq!(host.pending_len(), 0);
    intact(&lab);
    run.stop(&mut host);
    assert_eq!(run.observe().owners, 0);
}
#[test]
fn blueprint_create_rejects_foreign_frozen_resource_and_ancestor_or_stale_lifecycle_handles() {
    let lab = lab(false);
    let (mut run, mut host) = running(&lab);
    drain(&mut run, &mut host);
    let [a, _] = children(&lab, &run);
    let scope = command_scope(&run);
    let call = EffectCallId {
        frame: cell_id::SystemIdGenerator.generate(),
        invocation: scope.invocation,
        node: "forged-resource".into(),
        ordinal: 1,
    };
    let valid =
        crate::run_compile::frozen_reference(&lab.input.frozen, lab.child.asset, None).unwrap();
    let mut foreign = valid;
    foreign.resource = lab.grand.asset.into_raw();
    assert!(
        host.begin_task(
            &scope,
            &call,
            HostOperation::BlueprintCreate,
            HostValues::from([("resource".into(), Value::Resource(foreign))])
        )
        .is_err()
    );
    let mut wrong = valid;
    wrong.kind = ResourceKind::Ui;
    assert!(
        host.begin_task(
            &scope,
            &call,
            HostOperation::BlueprintCreate,
            HostValues::from([("resource".into(), Value::Resource(wrong))])
        )
        .is_err()
    );
    let mut stale = a;
    stale.generation += 1;
    assert!(lifecycle(&mut host, scope, HostOperation::BlueprintClose, stale).is_err());
    let child_instance = host.blueprint_child_for_test(a).unwrap().instance.unwrap();
    let child_scope = InvocationScope {
        owner: a,
        instance: child_instance,
        ..scope
    };
    assert!(
        lifecycle(
            &mut host,
            child_scope,
            HostOperation::BlueprintClose,
            run.root_owner()
        )
        .is_err(),
        "child cannot close its application ancestor"
    );
    assert_eq!(host.pending_len(), 0);
    assert_eq!(run.observe().owners, 3);
    intact(&lab);
    run.stop(&mut host);
}
#[test]
fn blueprint_exact_debug_install_creates_one_candidate_and_keeps_other_invocation_paused() {
    let lab = lab(false);
    let (mut run, mut host) = running(&lab);
    let mut lease = run.debug_on_start(61, &mut host).unwrap().unwrap();
    host.synchronize_gate(RuntimeRunState::Paused).unwrap();
    let mut selected = None;
    for _ in 0..16 {
        let report = if lease.core_pause_generation.is_some() {
            run.session_mut()
                .debug_control(&lease, DebugCommand::StepInto, &mut host)
                .unwrap()
        } else {
            run.session_mut().debug_advance(&lease, &mut host).unwrap()
        };
        if let Some(next) = report.lease {
            lease = next;
        }
        if let Some(permit) = report.install {
            selected = Some(permit);
            break;
        }
    }
    let permit = selected.expect("newly stepped create must issue an exact install permit");
    let identity = permit.identity().clone();
    assert_eq!(
        host.blueprint_pending_count_for_test(),
        1,
        "the other startup invocation has not executed"
    );
    assert_eq!(
        *host.blueprint_pending_identity_for_test(0).unwrap(),
        identity
    );
    assert!(host.debug_install_ready(run.session(), &identity).unwrap());
    let before = lab.handles.map(|id| {
        run.session()
            .variable(run.root_instance().unwrap(), id)
            .unwrap()
    });
    assert_eq!(before, [Value::None, Value::None]);
    let time = run.observe().active_time;
    run.session_mut()
        .with_debug_install(permit, |session| {
            host.pump_debug_install(session, &identity)
                .map_err(cell_runtime::RuntimeError::host_failure)
        })
        .unwrap();
    assert_eq!(run.observe().state, RuntimeRunState::Paused);
    assert_eq!(run.observe().active_time, time);
    assert_eq!(host.blueprint_child_count_for_test(), 1);
    assert!(host.blueprint_pending_count_for_test() == 0);
    assert!(host.blueprint_children_unstarted_for_test());
    host.pump(run.session_mut()).unwrap();
    for id in lab.handles {
        assert_eq!(
            run.session()
                .variable(run.root_instance().unwrap(), id)
                .unwrap(),
            Value::None,
            "install does not execute either caller continuation"
        );
    }
    assert_eq!(
        host.blueprint_child_count_for_test(),
        1,
        "ordinary paused pumping cannot execute the other startup invocation"
    );
    assert_eq!(run.observe().faulted_instances, 0);
    intact(&lab);
    // Stopping during the selected debug pause retires the installed Preparing
    // candidate and the other unexecuted startup invocation without firing Ready.
    run.stop(&mut host);
    assert_eq!(run.observe().owners, 0);
    assert_eq!(run.observe().instances, 0);
    assert_eq!(run.observe().tasks, 0);
    assert!(host.blueprint_child_count_for_test() == 0);
    assert_eq!(host.pending_len(), 0);
    assert!(host.take_outputs().is_empty());
}
