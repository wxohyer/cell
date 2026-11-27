//! Formal frozen Composite/VM integration. Author values live only in ProjectSession.
use crate::{
    application_run::ApplicationRun,
    application_runtime_host::ApplicationRuntimeHost,
    frozen_scene_input::prepare_scene,
    run_compile::{PreparedRunInput, prepare_run},
    run_input::*,
    runtime_ui_host::RuntimeUiHost,
};
use blueprint::HostOperation as H;
use blueprint_editor::*;
use cell_3d::{animation::*, asset::*, document::*};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use ui_editor::layout_document::IntoStoredSlot;

type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
/// Install two references to one current UI resource through the production Composite
/// helper, with a shared library code source and per-owner slot bindings.
fn shared_children_fixture() -> (Arc<PreparedRunInput>, VariableId, ui_editor::UiPublicSlotId) {
    shared_children_fixture_with_output(false)
}
pub(crate) fn shared_children_fixture_with_output(
    output: bool,
) -> (Arc<PreparedRunInput>, VariableId, ui_editor::UiPublicSlotId) {
    use blueprint_editor::library_document::{encode_library, library_asset_kind};
    use ui_editor::{
        layout_document::{LayoutDocument, UiLayoutNode},
        resource_instance::*,
    };
    let mut ids = SequenceIdGenerator::new(93_500_000);
    let project: db::ProjectId = ids.generate();
    let parent_asset: db::AssetId = ids.generate();
    let child_asset: db::AssetId = ids.generate();
    let second_child_asset: db::AssetId = ids.generate();
    let library_asset: db::AssetId = ids.generate();
    let registry = eui::WidgetFactoryRegistry::default();
    let mut definition = BlueprintDefinition::new(ids.generate());
    let variable = ids.generate();
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "InitialAndMountCount".into(),
        data_type: PinType::Number,
        default: AuthorValue::Number(0.),
    });
    let binding = ids.generate();
    definition.bindings.push(BindingDeclaration {
        id: binding,
        name: "Body".into(),
        kind: BindingKind::LocalTarget,
    });
    let export = ids.generate();
    definition.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: export,
        name: "InitialAndMountCount".into(),
        kind: InterfaceKind::Property,
        inputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: PinType::Number,
        }],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: PinType::Number,
        }],
        graph: None,
        variable: Some(variable),
        event: None,
    });
    let (g, entry) = handler(&mut definition, &mut ids, "ui.mount", None);
    let get = node(
        &mut definition,
        &mut ids,
        g,
        NodeTemplate::GetVariable,
        NodeProperty::Variable(Some(variable)),
    );
    let add = node(
        &mut definition,
        &mut ids,
        g,
        NodeTemplate::Add,
        NodeProperty::None,
    );
    let one = node(
        &mut definition,
        &mut ids,
        g,
        NodeTemplate::Float,
        NodeProperty::Float(1.),
    );
    let set = node(
        &mut definition,
        &mut ids,
        g,
        NodeTemplate::SetVariable,
        NodeProperty::Variable(Some(variable)),
    );
    edge(&mut definition, g, get, "out", add, "a");
    edge(&mut definition, g, one, "out", add, "b");
    edge(&mut definition, g, add, "result", set, "value");
    edge(&mut definition, g, entry, "then", set, "exec");
    if output {
        output_handler(&mut definition, &mut ids, "ui.mount", "SHARED_UI_READY");
        output_handler(&mut definition, &mut ids, "ui.unmount", "SHARED_UI_CLOSED");
    }
    let library = BlueprintLibraryDocument::new(
        definition.clone(),
        LibraryRequirements::<ProjectDomainAssetReference> {
            host_kind: LibraryHostKind::Ui,
            bindings: BTreeMap::from([(
                binding,
                BindingRequirement::Local {
                    object_kind: blueprint::ObjectKind::UiWidget,
                },
            )]),
        },
    );
    let slot_id = ids.generate();
    let mut child = LayoutDocument::new("child", UiLayoutNode::new("VBox"));
    let public_slot = ids.generate();
    child.public_slots.insert(
        public_slot,
        UiPublicSlot {
            id: public_slot,
            name: "Body".into(),
            target: child.root,
            layout: UiSlotLayout::Linear,
            cardinality: UiSlotCardinality::Multiple,
        },
    );
    child.attachment = Some(BehaviorAttachment {
        slot_id,
        source: BehaviorSource::Shared {
            resource: ProjectDomainAssetReference {
                asset: library_asset,
                expected_kind: Some(library_asset_kind()),
                pinned_revision: None,
            },
            definition: definition.id,
        },
        slot: BehaviorSlot {
            targets: BTreeMap::from([(
                binding,
                ui_editor::behavior::UiBehaviorTarget::Widget { node: child.root },
            )]),
            ..Default::default()
        },
    });
    let mut second_child = child.clone();
    second_child.attachment.as_mut().unwrap().slot_id = ids.generate();
    let mut property = crate::run_compile::test_support::public_signature(
        &definition,
        QualifiedInterface {
            project: project.into_raw(),
            owner_asset: child_asset.into_raw(),
            definition: definition.id,
            export,
        },
    )
    .unwrap();
    property.declaration_source = Some(DeclarationSource {
        project: project.into_raw(),
        asset: library_asset.into_raw(),
        definition: definition.id,
        pinned_revision: None,
    });
    let mut parent = LayoutDocument::new("parent", UiLayoutNode::new("HBox"));
    for index in 0..2 {
        let asset = if index == 0 {
            child_asset
        } else {
            second_child_asset
        };
        let mut property = property.clone();
        property.qualified.owner_asset = asset.into_raw();
        let mut node = UiLayoutNode::new("ResourceInstance");
        node.resource_instance = Some(UiResourceInstance {
            instance: ids.generate(),
            resource: ProjectDomainAssetReference {
                asset,
                expected_kind: Some(db::AssetKind::Custom("ui".into())),
                pinned_revision: None,
            },
            properties: BTreeMap::from([(
                export,
                UiConstructorProperty {
                    signature: property,
                    value: AuthorValue::Number(7.),
                },
            )]),
        });
        parent
            .add_node(
                parent.root,
                index,
                node,
                eui::LinearSlot {
                    grow: 1.,
                    cross_align: eui::Align::Stretch,
                    ..Default::default()
                }
                .into_stored(),
                &registry,
                Default::default(),
            )
            .unwrap();
    }
    let adapter = ui_editor::UiProjectAdapter::new();
    let mut assets = BTreeMap::new();
    let documents: [(db::AssetId, db::AssetKind, &str, Vec<u8>); 4] = [
        (
            parent_asset,
            db::AssetKind::Custom("ui".into()),
            "cell.ui",
            adapter.encode_layout(&parent).unwrap(),
        ),
        (
            child_asset,
            db::AssetKind::Custom("ui".into()),
            "cell.ui",
            adapter.encode_layout(&child).unwrap(),
        ),
        (
            library_asset,
            library_asset_kind(),
            "cell.blueprint_library",
            encode_library(&library).unwrap(),
        ),
        (
            second_child_asset,
            db::AssetKind::Custom("ui".into()),
            "cell.ui",
            adapter.encode_layout(&second_child).unwrap(),
        ),
    ];
    for (asset, kind, domain, bytes) in documents {
        let key = FrozenAssetKey {
            asset,
            pinned: None,
        };
        assets.insert(
            key,
            FrozenRunAsset {
                key,
                path: db::AssetPath::new(format!("{}.json", asset.as_raw())).unwrap(),
                kind,
                domain: domain.into(),
                saved_revision: None,
                author_revision: Some(1),
                dirty: true,
                fingerprint: db::BlobId::for_bytes(&bytes),
                bytes: Arc::new(bytes),
                references: vec![],
                blobs: Default::default(),
            },
        );
    }
    let root = FrozenAssetKey {
        asset: parent_asset,
        pinned: None,
    };
    let frozen = Arc::new(FrozenRunInput {
        project,
        project_revision: ProjectRevision::new(1),
        root,
        policy: RunReadPolicy::ConfirmedAuthor,
        fingerprint: assets[&root].fingerprint,
        floating: assets.keys().map(|key| (key.asset, *key)).collect(),
        assets,
        payload_bytes_limit: 64 * 1024 * 1024,
        author_cursor: None,
    });
    let prepared = prepare_run(frozen, &blueprint::builtin_operation_specs()).unwrap();
    (Arc::new(prepared), variable, public_slot)
}

#[test]
fn formal_shared_ui_output_keeps_host_assets_and_library_source_after_stop() {
    use crate::output_service::OutputOrigin;
    use blueprint::RuntimeMessageChannel;

    let (input, _, public_slot) = shared_children_fixture_with_output(true);
    let library_source = input.programs.values().next().unwrap().owner;
    let ui = RuntimeUiHost::new(
        input.clone(),
        eui::WidgetFactoryRegistry::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host = ApplicationRuntimeHost::new(input.clone(), ui).unwrap();
    let mut run = ApplicationRun::start(input, &mut host).unwrap();
    let host_assets = run
        .session()
        .observe_owners()
        .into_iter()
        .filter(|owner| owner.parent == Some(run.root_owner()))
        .map(|owner| {
            let resource = run
                .session()
                .public_slot(owner.handle, public_slot.into_raw())
                .unwrap()
                .resource;
            (owner.handle, db::AssetId::from_raw(resource.resource))
        })
        .collect::<BTreeMap<_, _>>();
    assert_eq!(host_assets.len(), 2);
    assert_ne!(host_assets.values().next(), host_assets.values().nth(1));
    settle(&mut run, &mut host);
    assert!(run.observe().diagnostics.is_empty());
    // Both startup output and cleanup output remain queued until the owners retire.
    run.stop(&mut host);
    assert!(run.session().observe_owners().is_empty());
    assert!(host.owner_metadata().is_empty());
    assert!(run.observe().diagnostics.is_empty());
    let outputs = host.take_outputs();
    assert_eq!(outputs.len(), 4);
    for (owner, asset) in host_assets {
        let display_name = run
            .frozen_input()
            .assets
            .values()
            .find(|frozen| frozen.key.asset == asset)
            .unwrap()
            .path
            .as_str()
            .rsplit('/')
            .next()
            .unwrap();
        let messages = outputs
            .iter()
            .filter(|output| output.message.scope.owner == owner)
            .collect::<Vec<_>>();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].message.text, "SHARED_UI_READY");
        assert_eq!(messages[1].message.text, "SHARED_UI_CLOSED");
        for output in messages {
            assert_eq!(output.message.channel, RuntimeMessageChannel::Console);
            assert_eq!(output.origin.origin, OutputOrigin::Ui);
            assert_eq!(output.origin.asset, Some(asset));
            assert_eq!(output.origin.display_name, display_name);
            assert_eq!(output.message.source.owner, library_source);
            assert_ne!(output.message.source.owner.resource, asset.into_raw());
        }
    }
    assert!(host.take_outputs().is_empty());
}

#[test]
fn formal_shared_ui_output_budget_counts_origin_and_rejects_batch_atomically() {
    use cell_player::application_runtime_host::RuntimeOutput;
    use cell_runtime::HostDispatcher;

    let (input, _, _) = shared_children_fixture_with_output(true);
    let ui = RuntimeUiHost::new(
        input.clone(),
        eui::WidgetFactoryRegistry::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host = ApplicationRuntimeHost::new(input.clone(), ui).unwrap();
    let mut run = ApplicationRun::start(input, &mut host).unwrap();
    settle(&mut run, &mut host);
    assert!(run.observe().diagnostics.is_empty());
    let sample = host.take_outputs().into_iter().next().unwrap();
    assert!(host.output_queue_len_for_test() == 0);
    assert_eq!(host.output_queue_bytes_for_test(), 0);
    assert!(
        host.owner_metadata()
            .iter()
            .any(|(owner, _, _)| *owner == sample.scope.owner)
    );

    let scope = sample.message.scope;
    let call = sample.message.call.clone();
    let mut oversized = sample.message.clone();
    let metadata_bytes = oversized.byte_len() - oversized.text.len();
    oversized.text = "x".repeat(1024 * 1024 - metadata_bytes);
    assert_eq!(oversized.byte_len(), 1024 * 1024);
    oversized.validate().unwrap();
    // The protocol payload fits; the retained envelope and exact source identity
    // make it exceed the shared runtime queue's budget.
    assert!(
        host.publish_messages(&scope, &call, vec![oversized.clone()])
            .is_err()
    );
    assert!(host.output_queue_len_for_test() == 0);
    assert_eq!(host.output_queue_bytes_for_test(), 0);
    // A preceding small message must not be retained from a rejected batch.
    assert!(
        host.publish_messages(&scope, &call, vec![sample.message.clone(), oversized])
            .is_err()
    );
    assert!(host.output_queue_len_for_test() == 0);
    assert_eq!(host.output_queue_bytes_for_test(), 0);

    host.publish_messages(&scope, &call, vec![sample.message.clone()])
        .unwrap();
    assert_eq!(host.output_queue_len_for_test(), 1);
    assert_eq!(
        host.output_queue_bytes_for_test(),
        std::mem::size_of::<RuntimeOutput>() + sample.message.byte_len()
    );
    let outputs = host.take_outputs();
    assert_eq!(outputs.len(), 1);
    assert_eq!(outputs[0].message, sample.message);
    assert_eq!(outputs[0].origin, sample.origin);
    assert!(host.output_queue_len_for_test() == 0);
    assert_eq!(host.output_queue_bytes_for_test(), 0);
    run.stop(&mut host);
}

#[test]
fn constructor_properties_require_the_registered_typed_signature() {
    let (mut input, variable, _) = shared_children_fixture();
    let key = *input.programs.keys().next().unwrap();
    let program = &input.programs[&key];
    let (&export, interface) = program.public_interfaces.iter().next().unwrap();
    let mut signature = interface.signature.clone();
    signature.qualified.owner_asset = key.asset.into_raw();
    let properties = BTreeMap::from([(
        export,
        ui_editor::resource_instance::UiConstructorProperty {
            signature,
            value: AuthorValue::Number(11.),
        },
    )]);
    let values = super::constructor_overrides(&input, key, &properties).unwrap();
    assert_eq!(values[&variable], blueprint::Value::Float(11.));

    let prepared = Arc::get_mut(&mut input).unwrap();
    Arc::make_mut(prepared.programs.get_mut(&key).unwrap())
        .public_signatures
        .remove(&export);
    assert_eq!(
        super::constructor_overrides(&input, key, &properties).unwrap_err(),
        "构造属性缺少类型化公开签名"
    );
    assert!(
        super::constructor_overrides(&input, key, &BTreeMap::new())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn formal_shared_ui_children_install_ctor_slots_once_and_isolate_variables() {
    use crate::application_run::ApplicationHost;
    use blueprint::{RuntimeHandle, Value};
    let (input, variable, public_slot) = shared_children_fixture();
    let author_bytes = input
        .frozen
        .assets
        .iter()
        .map(|(key, asset)| (*key, asset.bytes.clone()))
        .collect::<BTreeMap<_, _>>();
    let child_key = *input.binding_plans.keys().next().unwrap();
    let code = input.programs[&child_key].clone();
    assert_eq!(input.binding_plans.len(), 2);
    assert!(
        input
            .programs
            .values()
            .all(|program| Arc::ptr_eq(program, &code))
    );
    assert_ne!(code.owner.resource, child_key.asset.into_raw());
    let ui = RuntimeUiHost::new(
        input.clone(),
        eui::WidgetFactoryRegistry::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host = ApplicationRuntimeHost::new(input.clone(), ui).unwrap();
    let mut run = ApplicationRun::start(input.clone(), &mut host).unwrap();
    let children = run
        .session()
        .observe_owners()
        .into_iter()
        .filter(|owner| owner.parent == Some(run.root_owner()))
        .collect::<Vec<_>>();
    assert_eq!(children.len(), 2);
    let instances = children
        .iter()
        .map(|owner| {
            assert_eq!(owner.instances.len(), 1);
            owner.instances[0]
        })
        .collect::<Vec<_>>();
    assert_ne!(instances[0], instances[1]);
    for child in &children {
        let handle = run
            .session()
            .public_slot(child.handle, public_slot.into_raw())
            .unwrap();
        let public = run
            .session()
            .observe_public_interfaces(child.instances[0])
            .unwrap();
        assert_eq!(Some(handle.resource), public[0].endpoint_source);
        assert_eq!(
            public[0].signature.qualified.owner_asset,
            handle.resource.resource
        );
        run.session()
            .validate_handle(RuntimeHandle::PublicSlot(handle))
            .unwrap();
        assert_eq!(
            run.session()
                .variable(child.instances[0], variable)
                .unwrap(),
            Value::Float(7.)
        );
    }
    for _ in 0..3 {
        run.tick(Duration::ZERO, &mut host).unwrap();
        host.pump(run.session_mut()).unwrap();
    }
    for instance in &instances {
        assert_eq!(
            run.session().variable(*instance, variable).unwrap(),
            Value::Float(8.)
        );
    }
    // Re-enumeration never installs/starts either accepted static child again.
    let root_owner = run.root_owner();
    host.prepare_runtime_children(run.session_mut(), root_owner)
        .unwrap();
    run.tick(Duration::ZERO, &mut host).unwrap();
    assert_eq!(
        run.session()
            .observe_owners()
            .iter()
            .filter(|owner| owner.parent == Some(run.root_owner()))
            .count(),
        2
    );
    run.session_mut()
        .set_variable(instances[0], variable, Value::Float(90.))
        .unwrap();
    assert_eq!(
        run.session().variable(instances[1], variable).unwrap(),
        Value::Float(8.)
    );
    assert!(Arc::ptr_eq(&code, &input.programs[&child_key]));
    run.stop(&mut host);
    for (key, bytes) in author_bytes {
        assert_eq!(input.frozen.assets[&key].bytes, bytes);
    }
}

#[test]
fn formal_shared_ui_binding_slot_mismatch_rolls_back_all_candidates() {
    let (input, _, _) = shared_children_fixture();
    let mut prepared = Arc::try_unwrap(input).ok().unwrap();
    prepared
        .binding_plans
        .values_mut()
        .next()
        .unwrap()
        .binding_owner
        .slot = SequenceIdGenerator::new(98_000_000).generate();
    let input = Arc::new(prepared);
    let ui = RuntimeUiHost::new(
        input.clone(),
        eui::WidgetFactoryRegistry::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host = ApplicationRuntimeHost::new(input.clone(), ui).unwrap();
    assert!(ApplicationRun::start(input, &mut host).is_err());
    assert!(host.owner_metadata().is_empty());
    assert_eq!(host.pending_len(), 0);
}

#[test]
fn debug_start_selects_actual_child_when_ui_root_has_no_behavior() {
    use blueprint::{DebugCommand, Value};
    let (input, variable, _) = shared_children_fixture();
    let ui = RuntimeUiHost::new(
        input.clone(),
        eui::WidgetFactoryRegistry::default(),
        eui::FontAtlas::default_shared(),
        eui::UiTextureAtlas::default_shared(),
        eui::Theme::default(),
    );
    let mut host = ApplicationRuntimeHost::new(input.clone(), ui).unwrap();
    let mut run = ApplicationRun::start(input, &mut host).unwrap();
    assert!(run.root_instance().is_none());
    let mut lease = run.debug_on_start(59, &mut host).unwrap().unwrap();
    host.synchronize_gate(cell_runtime::RunState::Paused)
        .unwrap();
    assert_ne!(lease.scope.owner, run.root_owner());
    let instances = run
        .session()
        .observe_owners()
        .iter()
        .flat_map(|owner| owner.instances.iter().copied())
        .collect::<Vec<_>>();
    assert_eq!(instances.len(), 2);
    for instance in &instances {
        assert_eq!(
            run.session().variable(*instance, variable).unwrap(),
            Value::Float(7.)
        );
    }
    let selected = lease.scope.instance;
    for _ in 0..32 {
        let report = run
            .session_mut()
            .debug_control(&lease, DebugCommand::StepInto, &mut host)
            .unwrap();
        if matches!(report.state, cell_runtime::DebugTargetState::Completed) {
            break;
        }
        lease = report.lease.unwrap();
    }
    assert_eq!(
        run.session().variable(selected, variable).unwrap(),
        Value::Float(8.)
    );
    for instance in instances {
        if instance != selected {
            assert_eq!(
                run.session().variable(instance, variable).unwrap(),
                Value::Float(7.)
            );
        }
    }
    assert_eq!(run.observe().state, cell_runtime::RunState::Paused);
    run.stop(&mut host);
}

pub(super) fn graph(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    name: &str,
) -> GraphId {
    let id = ids.generate();
    def.graphs.push(GraphDefinition {
        locals: vec![],
        id,
        name: name.into(),
        data: Default::default(),
    });
    id
}
pub(super) fn node(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    g: GraphId,
    kind: NodeTemplate,
    property: NodeProperty,
) -> NodeId {
    let id = ids.generate();
    def.graphs
        .iter_mut()
        .find(|x| x.id == g)
        .unwrap()
        .data
        .nodes
        .push(NodeData::new(id, kind));
    if kind.has_dynamic_signature() {
        author_signature::configure_node(
            def,
            g,
            id,
            property,
            &blueprint::builtin_operation_specs(),
        )
        .unwrap_or_else(|error| panic!("configure {kind:?}: {error:?}"));
    } else {
        def.graphs
            .iter_mut()
            .find(|graph| graph.id == g)
            .unwrap()
            .data
            .nodes
            .iter_mut()
            .find(|node| node.id == id)
            .unwrap()
            .property = property;
    }
    id
}
pub(super) fn edge(
    def: &mut BlueprintDefinition,
    g: GraphId,
    from: NodeId,
    out: &str,
    to: NodeId,
    input: &str,
) {
    let data = def.graphs.iter_mut().find(|x| x.id == g).unwrap();
    let pin = |id, key: &str| {
        let n = data.data.nodes.iter().find(|n| n.id == id).unwrap();
        let key = if key == "out" && n.pin_count() == 1 && n.pin(0).unwrap().id.as_ref() == "value"
        {
            "value"
        } else {
            key
        };
        (0..n.pin_count())
            .find(|i| n.pin(*i).unwrap().id.as_ref() == key)
            .map(|i| n.pins[i])
            .unwrap_or_else(|| panic!("missing pin {key} in {:?}", n.template))
    };
    data.data.connections.push(ConnectionData {
        from_node: from,
        from_pin: pin(from, out),
        to_node: to,
        to_pin: pin(to, input),
    });
}
pub(super) fn bind(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    name: &str,
    kind: BindingKind,
) -> BindingId {
    let id = ids.generate();
    def.bindings.push(BindingDeclaration {
        id,
        name: name.into(),
        kind,
    });
    id
}
pub(super) fn handler(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    event_name: &str,
    target: Option<BindingId>,
) -> (GraphId, NodeId) {
    let g = match def.main_event_graph {
        Some(graph) => graph,
        None => {
            let graph = graph(def, ids, "Main");
            def.main_event_graph = Some(graph);
            graph
        }
    };
    let event = ids.generate();
    let entry = node(def, ids, g, NodeTemplate::BeginPlay, NodeProperty::None);
    def.events.push(EventDeclaration {
        host_event: Some(event_name.into()),
        entry: Some(entry),
        id: event,
        name: event_name.into(),
        parameters: vec![],
    });
    def.handlers.push(EventHandlerDeclaration {
        id: ids.generate(),
        event,
        graph: g,
        entry,
        target,
        host_event: event_name.into(),
    });
    (g, entry)
}
pub(super) fn host_node(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    g: GraphId,
    operation: H,
) -> NodeId {
    let kind = match operation.kind() {
        blueprint::HostOperationKind::Query => NodeTemplate::HostQuery,
        blueprint::HostOperationKind::Command => NodeTemplate::HostCommand,
        blueprint::HostOperationKind::Task => NodeTemplate::HostTask,
    };
    node(
        def,
        ids,
        g,
        kind,
        NodeProperty::HostCall(HostCallProperty {
            operation: Some(operation),
            version: 1,
        }),
    )
}
fn log_handler(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    name: &str,
    text: &str,
) {
    let (g, entry) = handler(def, ids, name, None);
    let log = host_node(def, ids, g, H::RuntimeLog);
    let text = node(
        def,
        ids,
        g,
        NodeTemplate::String,
        NodeProperty::Text(text.into()),
    );
    edge(def, g, entry, "then", log, "exec");
    edge(def, g, text, "out", log, "value");
}
fn output_handler(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    event_name: &str,
    text: &str,
) {
    let (g, entry) = handler(def, ids, &format!("output.{event_name}"), None);
    def.handlers.last_mut().unwrap().host_event = event_name.into();
    def.events.last_mut().unwrap().host_event = Some(event_name.into());
    let print = node(
        def,
        ids,
        g,
        NodeTemplate::PrintString,
        NodeProperty::PrintString(PrintStringProperty {
            text: text.into(),
            print_to_screen: false,
            print_to_log: true,
            ..Default::default()
        }),
    );
    edge(def, g, entry, "then", print, "exec");
}
struct Engine {
    doc: PrefabDocument,
    exports: BTreeMap<String, ExportId>,
}

pub(super) fn settle(run: &mut ApplicationRun, host: &mut ApplicationRuntimeHost) {
    for _ in 0..32 {
        run.tick(Duration::ZERO, host).unwrap();
        host.pump(run.session_mut()).unwrap();
        if run.observe().ready_items == 0
            && host.pending_len() == 0
            && run.observe().queued_events == 0
            && run.observe().tasks == 0
        {
            return;
        }
    }
    panic!("runtime did not settle: {:?}", run.observe());
}
