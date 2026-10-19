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
struct Port<'a> {
    session: &'a Session,
    principal: &'a PrincipalContext,
    manifest: db::ProjectManifest,
}
impl ProjectSessionQueryPort for Port<'_> {
    fn manifest(&self) -> &db::ProjectManifest {
        &self.manifest
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        Ok(self.session.state().catalog.clone())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
        Ok(self.session.history_state())
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
        Ok(project_explorer_snapshot_from_resource_state(
            &self.manifest,
            self.session.state(),
            self.session.revision(),
            false,
        ))
    }
    fn authorize_asset_views(
        &self,
        project: db::ProjectId,
        assets: &[db::AssetId],
        revision: ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        self.session
            .authorize_asset_views(self.principal, project, assets, revision)
    }
    fn read_resource_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            self.session
                .read_resource_blob(self.principal, &request, &context)
                .await
        })
    }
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
fn engine(
    ids: &mut SequenceIdGenerator,
    asset: db::AssetId,
    model: db::AssetId,
    clip: db::AssetId,
) -> Engine {
    let mut doc = PrefabDocument::new(asset, "Engine");
    let root = doc.root;
    doc.scene
        .add_component(
            ids,
            root,
            SceneComponentKind::MeshRenderer {
                model,
                material_bindings: vec![],
                cast_shadows: true,
                receive_shadows: true,
            },
        )
        .unwrap();
    let animator = doc
        .scene
        .add_component(
            ids,
            root,
            SceneComponentKind::Animator {
                controller: None,
                clips: vec![clip],
                autoplay: false,
                speed: 1.,
            },
        )
        .unwrap();
    let mut def = BlueprintDefinition::new(ids.generate());
    let binding = bind(&mut def, ids, "Animator", BindingKind::LocalTarget);
    let mut exports = BTreeMap::new();
    for (name, op, arg) in [
        ("Play", H::AnimatorPlay, None),
        ("Pause", H::AnimatorPause, None),
        ("Seek", H::AnimatorSeek, Some("time")),
        ("Speed", H::AnimatorSetSpeed, Some("value")),
        ("Phase", H::AnimatorGetPhase, None),
    ] {
        let g = graph(&mut def, ids, name);
        let export = ids.generate();
        let output = if name == "Phase" {
            vec![PortDeclaration {
                id: ids.generate(),
                name: "phase".into(),
                data_type: PinType::Number,
            }]
        } else {
            vec![]
        };
        let input = arg
            .map(|_| PortDeclaration {
                id: ids.generate(),
                name: "value".into(),
                data_type: PinType::Number,
            })
            .into_iter()
            .collect::<Vec<_>>();
        def.interfaces.push(InterfaceDeclaration {
            purity: Default::default(),
            visibility: Default::default(),
            id: export,
            name: name.into(),
            kind: if name == "Phase" {
                InterfaceKind::Function
            } else {
                InterfaceKind::Command
            },
            inputs: input.clone(),
            outputs: output.clone(),
            graph: Some(g),
            variable: None,
            event: None,
        });
        let function_anchors = if name == "Phase" {
            blueprint_editor::function_layout::initialize_function(&mut def, export).unwrap();
            let data = def.graph(g).unwrap();
            Some((data.nodes[0].id, data.nodes[1].id))
        } else {
            None
        };
        let entry = function_anchors.map_or_else(
            || {
                node(
                    &mut def,
                    ids,
                    g,
                    NodeTemplate::BeginPlay,
                    NodeProperty::None,
                )
            },
            |(entry, _)| entry,
        );
        let host = host_node(&mut def, ids, g, op);
        let target = node(
            &mut def,
            ids,
            g,
            NodeTemplate::GetBinding,
            NodeProperty::Binding(Some(binding)),
        );
        edge(&mut def, g, target, "out", host, "target");
        let ret = function_anchors.map_or_else(
            || {
                node(
                    &mut def,
                    ids,
                    g,
                    NodeTemplate::Return,
                    NodeProperty::Export(Some(export)),
                )
            },
            |(_, ret)| ret,
        );
        if op.kind() == blueprint::HostOperationKind::Query {
            edge(&mut def, g, host, "phase", ret, &output[0].id.to_string());
        } else {
            edge(&mut def, g, entry, "then", host, "exec");
            edge(&mut def, g, host, "then", ret, "exec");
        }
        if let Some(key) = arg {
            let value = node(
                &mut def,
                ids,
                g,
                NodeTemplate::EventParameter,
                NodeProperty::Parameter(Some(input[0].id)),
            );
            edge(&mut def, g, value, "out", host, key);
        }
        if name == "Play" {
            let value = node(
                &mut def,
                ids,
                g,
                NodeTemplate::Name,
                NodeProperty::Text("Cycle".into()),
            );
            edge(&mut def, g, value, "out", host, "clip");
        }
        exports.insert(name.into(), export);
    }
    log_handler(&mut def, ids, "prefab.ready", "ENGINE_READY");
    log_handler(&mut def, ids, "prefab.closed", "ENGINE_CLOSED");
    doc.scene.attachment = Some(blueprint_editor::BehaviorAttachment::from_inline(
        ids.generate(),
        EmbeddedBehavior {
            definition: def,
            slot: BehaviorSlot {
                targets: BTreeMap::from([(
                    binding,
                    SceneBehaviorTarget::Component {
                        entity: root,
                        component: animator,
                    },
                )]),
                ..Default::default()
            },
        },
    ));
    Engine { doc, exports }
}
fn import(
    def: &mut BlueprintDefinition,
    ids: &mut SequenceIdGenerator,
    binding: BindingId,
    project: db::ProjectId,
    asset: db::AssetId,
    target: &BlueprintDefinition,
    export: ExportId,
) -> InterfaceImportId {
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
    let id = ids.generate();
    def.imports.push(InterfaceImport {
        id,
        name: format!("{}_{}", asset, export),
        binding,
        signature,
    });
    id
}
struct Panel {
    doc: ui_editor::layout_document::LayoutDocument,
    target_export: ExportId,
    target_var: VariableId,
    phase_var: VariableId,
    buttons: BTreeMap<String, ui_editor::UiNodeId>,
}
fn panel(
    ids: &mut SequenceIdGenerator,
    project: db::ProjectId,
    engine_asset: db::AssetId,
    engine: &Engine,
) -> Panel {
    use ui_editor::layout_document::*;
    let mut doc = LayoutDocument::new("EnginePanel", UiLayoutNode::new("VBox"));
    let registry = eui::WidgetFactoryRegistry::default();
    let mut def = BlueprintDefinition::new(ids.generate());
    let engine_binding = bind(&mut def, ids, "EngineResource", BindingKind::Resource);
    let target_var = ids.generate();
    let phase_var = ids.generate();
    def.variables.extend([
        VariableDeclaration {
            id: target_var,
            name: "TargetEngine".into(),
            data_type: PinType::Handle,
            default: AuthorValue::None,
        },
        VariableDeclaration {
            id: phase_var,
            name: "LastPhase".into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(-1.),
        },
    ]);
    let target_export = ids.generate();
    def.interfaces.push(InterfaceDeclaration {
        purity: Default::default(),
        visibility: Default::default(),
        id: target_export,
        name: "TargetEngine".into(),
        kind: InterfaceKind::Property,
        inputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: PinType::Handle,
        }],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: PinType::Handle,
        }],
        graph: None,
        variable: Some(target_var),
        event: None,
    });
    let mut buttons = BTreeMap::new();
    let mut targets = BTreeMap::new();
    for name in ["Play", "Pause", "Seek", "Speed", "Phase"] {
        let mut button = UiLayoutNode::new("Button");
        button.text = name.into();
        let id = doc
            .add_node(
                doc.root,
                doc.nodes[&doc.root].children.len(),
                button,
                doc.default_slot(doc.root, &registry).unwrap(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        buttons.insert(name.into(), id);
        let binding = bind(&mut def, ids, name, BindingKind::LocalTarget);
        targets.insert(
            binding,
            ui_editor::behavior::UiBehaviorTarget::Widget { node: id },
        );
        let signature = crate::run_compile::test_support::public_signature(
            engine
                .doc
                .scene
                .attachment
                .as_ref()
                .unwrap()
                .inline_definition()
                .unwrap(),
            QualifiedInterface {
                project: project.into_raw(),
                owner_asset: engine_asset.into_raw(),
                definition: engine
                    .doc
                    .scene
                    .attachment
                    .as_ref()
                    .unwrap()
                    .inline_definition()
                    .unwrap()
                    .id,
                export: engine.exports[name],
            },
        )
        .unwrap();
        let imported = import(
            &mut def,
            ids,
            engine_binding,
            project,
            engine_asset,
            engine
                .doc
                .scene
                .attachment
                .as_ref()
                .unwrap()
                .inline_definition()
                .unwrap(),
            engine.exports[name],
        );
        let (g, entry) = handler(&mut def, ids, "ui.activate", Some(binding));
        let receiver = node(
            &mut def,
            ids,
            g,
            NodeTemplate::GetVariable,
            NodeProperty::Variable(Some(target_var)),
        );
        let call = node(
            &mut def,
            ids,
            g,
            NodeTemplate::PublicCall,
            NodeProperty::PublicInterface(PublicInterfaceProperty {
                import: Some(imported),
                event: None,
            }),
        );
        edge(&mut def, g, entry, "then", call, "exec");
        edge(&mut def, g, receiver, "out", call, "target");
        if let Some(input) = signature.inputs.first() {
            let value = node(
                &mut def,
                ids,
                g,
                NodeTemplate::Float,
                NodeProperty::Float(if name == "Seek" { 0.25 } else { 2. }),
            );
            edge(&mut def, g, value, "out", call, &input.id.to_string());
        }
        if name == "Phase" {
            let set = node(
                &mut def,
                ids,
                g,
                NodeTemplate::SetVariable,
                NodeProperty::Variable(Some(phase_var)),
            );
            edge(&mut def, g, call, "completed", set, "exec");
            edge(
                &mut def,
                g,
                call,
                &signature.outputs[0].id.to_string(),
                set,
                "value",
            );
        }
    }
    doc.attachment = Some(blueprint_editor::BehaviorAttachment::from_inline(
        ids.generate(),
        ui_editor::behavior::UiEmbeddedBehavior {
            definition: def,
            slot: BehaviorSlot {
                targets,
                resources: BTreeMap::from([(
                    engine_binding,
                    ProjectDomainAssetReference {
                        asset: engine_asset,
                        expected_kind: Some(db::AssetKind::Prefab),
                        pinned_revision: None,
                    },
                )]),
                ..Default::default()
            },
        },
    ));
    Panel {
        doc,
        target_export,
        target_var,
        phase_var,
        buttons,
    }
}
fn lesson(
    ids: &mut SequenceIdGenerator,
    project: db::ProjectId,
    asset: db::AssetId,
    engine_asset: db::AssetId,
    engine: &Engine,
    panel_asset: db::AssetId,
    panel: &Panel,
) -> SceneDocument {
    let mut doc = SceneDocument::new("Lesson");
    let mut components = Vec::new();
    for name in ["A", "B"] {
        let entity = doc
            .instantiate_prefab(ids, None, engine_asset, name)
            .unwrap();
        components.push(
            *doc.entities[&entity]
                .components
                .iter()
                .find(|id| {
                    matches!(
                        doc.components[id].kind,
                        SceneComponentKind::PrefabInstance { .. }
                    )
                })
                .unwrap(),
        );
    }
    let mut def = BlueprintDefinition::new(ids.generate());
    let ui_resource = bind(&mut def, ids, "PanelResource", BindingKind::Resource);
    let imported = import(
        &mut def,
        ids,
        ui_resource,
        project,
        panel_asset,
        panel
            .doc
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap(),
        panel.target_export,
    );
    let setter_input = def
        .imports
        .iter()
        .find(|i| i.id == imported)
        .unwrap()
        .signature
        .inputs[0]
        .id
        .to_string();
    let (g, entry) = handler(&mut def, ids, "scene.ready", None);
    let mut previous = (entry, "then");
    let mut targets = BTreeMap::new();
    for (component, region) in components.into_iter().zip(["left", "right"]) {
        let binding = bind(&mut def, ids, region, BindingKind::LocalTarget);
        targets.insert(
            binding,
            SceneBehaviorTarget::Component {
                entity: doc.components[&component].entity,
                component,
            },
        );
        let component_node = node(
            &mut def,
            ids,
            g,
            NodeTemplate::GetBinding,
            NodeProperty::Binding(Some(binding)),
        );
        let query = host_node(&mut def, ids, g, H::SceneGetPrefabInstance);
        edge(&mut def, g, component_node, "out", query, "target");
        let resource = node(
            &mut def,
            ids,
            g,
            NodeTemplate::GetBinding,
            NodeProperty::Binding(Some(ui_resource)),
        );
        let create = host_node(&mut def, ids, g, H::UiCreate);
        edge(&mut def, g, previous.0, previous.1, create, "exec");
        edge(&mut def, g, resource, "out", create, "resource");
        let setter = node(
            &mut def,
            ids,
            g,
            NodeTemplate::SetPublicProperty,
            NodeProperty::PublicInterface(PublicInterfaceProperty {
                import: Some(imported),
                event: None,
            }),
        );
        edge(&mut def, g, create, "completed", setter, "exec");
        edge(&mut def, g, create, "instance", setter, "target");
        edge(&mut def, g, query, "instance", setter, &setter_input);
        let mount = host_node(&mut def, ids, g, H::UiMount);
        let region_node = node(
            &mut def,
            ids,
            g,
            NodeTemplate::Name,
            NodeProperty::Text(region.into()),
        );
        edge(&mut def, g, setter, "completed", mount, "exec");
        edge(&mut def, g, create, "instance", mount, "instance");
        edge(&mut def, g, region_node, "out", mount, "region");
        previous = (mount, "then");
    }
    let log = host_node(&mut def, ids, g, H::RuntimeLog);
    let text = node(
        &mut def,
        ids,
        g,
        NodeTemplate::String,
        NodeProperty::Text("SCENE_READY".into()),
    );
    edge(&mut def, g, previous.0, previous.1, log, "exec");
    edge(&mut def, g, text, "out", log, "value");
    log_handler(&mut def, ids, "scene.closed", "SCENE_CLOSED");
    doc.attachment = Some(blueprint_editor::BehaviorAttachment::from_inline(
        ids.generate(),
        EmbeddedBehavior {
            definition: def,
            slot: BehaviorSlot {
                targets,
                resources: BTreeMap::from([(
                    ui_resource,
                    SceneBehaviorResource {
                        asset: panel_asset,
                        kind: db::AssetKind::Custom("ui".into()),
                        revision: None,
                    },
                )]),
                ..Default::default()
            },
        },
    ));
    let _ = (asset, engine);
    doc
}
fn tiny_model() -> (ModelAsset, Vec<u8>) {
    let mut bytes = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    bytes.extend([0_u32, 1, 2].into_iter().flat_map(u32::to_le_bytes));
    let id = |text: &str| LocalId::new(text).unwrap();
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: "geometry".into(),
            blob: db::BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![ModelNode {
            id: id("root"),
            name: "Rotor".into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(id("mesh")),
        }],
        meshes: vec![ModelMesh {
            id: id("mesh"),
            primitives: vec![MeshPrimitive {
                id: id("triangle"),
                positions: TypedStream {
                    format: ElementFormat::F32x3,
                    count: 3,
                    stride: 12,
                    chunks: vec![BlobSpan {
                        role: "geometry".into(),
                        offset: 0,
                        len: 36,
                    }],
                },
                indices: TypedStream {
                    format: ElementFormat::U32,
                    count: 3,
                    stride: 4,
                    chunks: vec![BlobSpan {
                        role: "geometry".into(),
                        offset: 36,
                        len: 12,
                    }],
                },
                normals: None,
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                material_slot: None,
                bounds: Bounds {
                    min: [0.; 3],
                    max: [1., 1., 0.],
                },
            }],
        }],
        material_slots: vec![],
        lighting: None,
        skinning: None,
    };
    (model, bytes)
}
pub(super) struct Fixture {
    pub(super) session: Session,
    pub(super) prepared: Arc<PreparedRunInput>,
    panel: Panel,
}
impl Fixture {
    pub(super) fn button(&self, name: &str) -> ui_editor::UiNodeId {
        self.panel.buttons[name]
    }
}

async fn fixture() -> Fixture {
    fixture_with_mutator(None).await
}
pub(super) async fn fixture_with_mutator(
    mutate: Option<
        fn(
            &mut SceneDocument,
            &mut ui_editor::layout_document::LayoutDocument,
            &mut SequenceIdGenerator,
            db::AssetId,
        ),
    >,
) -> Fixture {
    fixture_with_mutator_and_output(mutate, false).await
}
async fn fixture_with_mutator_and_output(
    mutate: Option<
        fn(
            &mut SceneDocument,
            &mut ui_editor::layout_document::LayoutDocument,
            &mut SequenceIdGenerator,
            db::AssetId,
        ),
    >,
    output: bool,
) -> Fixture {
    let mut ids = SequenceIdGenerator::new(77_800_000);
    let project = ids.generate();
    let principal = PrincipalContext::new(ids.generate());
    let (scene_id, prefab_id, panel_id, model_id, clip_id) = (
        ids.generate(),
        ids.generate(),
        ids.generate(),
        ids.generate(),
        ids.generate(),
    );
    let mut engine = engine(&mut ids, prefab_id, model_id, clip_id);
    let mut panel = panel(&mut ids, project, prefab_id, &engine);
    let mut scene = lesson(
        &mut ids, project, scene_id, prefab_id, &engine, panel_id, &panel,
    );
    if output {
        for (definition, ready, closed, prefix) in [
            (
                &mut scene
                    .attachment
                    .as_mut()
                    .unwrap()
                    .inline_definition_mut()
                    .unwrap(),
                "scene.ready",
                "scene.closed",
                "SCENE_OUTPUT",
            ),
            (
                &mut engine
                    .doc
                    .scene
                    .attachment
                    .as_mut()
                    .unwrap()
                    .inline_definition_mut()
                    .unwrap(),
                "prefab.ready",
                "prefab.closed",
                "PREFAB_OUTPUT",
            ),
            (
                &mut panel
                    .doc
                    .attachment
                    .as_mut()
                    .unwrap()
                    .inline_definition_mut()
                    .unwrap(),
                "ui.mount",
                "ui.unmount",
                "UI_OUTPUT",
            ),
        ] {
            output_handler(definition, &mut ids, ready, &format!("{prefix}_READY"));
            output_handler(definition, &mut ids, closed, &format!("{prefix}_CLOSED"));
        }
    }
    let (model, geometry) = tiny_model();
    let model_doc = AssetDocument::new(AssetData::Model(model));
    let clip_doc = AssetDocument::new(AssetData::Animation(AnimationAsset {
        clip: AnimationClip {
            name: "Cycle".into(),
            duration: 1.,
            tracks: vec![NodeAnimationTrack {
                node: LocalId::new("root").unwrap(),
                translation: Some(AnimationChannel {
                    interpolation: Interpolation::Linear,
                    components: 3,
                    times: vec![0., 1.],
                    values: vec![0., 0., 0., 2., 0., 0.],
                    in_tangents: None,
                    out_tangents: None,
                }),
                rotation: None,
                scale: None,
            }],
        },
    }));
    let authored = [
        (
            scene_id,
            db::AssetKind::Scene,
            "Lesson.scene",
            "cell.scene",
            scene_editor::SceneProjectAdapter::new()
                .encode(&scene)
                .unwrap(),
        ),
        (
            prefab_id,
            db::AssetKind::Prefab,
            "Engine.prefab",
            "cell.prefab",
            scene_editor::PrefabProjectAdapter::new()
                .encode(&engine.doc)
                .unwrap(),
        ),
        (
            panel_id,
            db::AssetKind::Custom("ui".into()),
            "EnginePanel.eui",
            "cell.ui",
            ui_editor::UiProjectAdapter::new()
                .encode_layout(&panel.doc)
                .unwrap(),
        ),
    ];
    let published = [
        (model_id, model_doc, db::AssetKind::Model, "Engine.model"),
        (
            clip_id,
            clip_doc,
            db::AssetKind::Animation,
            "Cycle.animation",
        ),
    ];
    let mut catalog = db::ResourceCatalog::new(project, "EngineControl integration");
    let storage = MemoryStorage::default();
    let mut assets = BTreeMap::new();
    let mut floating = BTreeMap::new();
    for capability in [
        "asset.view",
        "project.checkpoint",
        "project.domain.edit",
        "project.domain.commit",
    ] {
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                capability.parse().unwrap(),
                db::project_scope(&catalog).unwrap(),
                Effect::Allow,
            ))
            .unwrap();
    }
    for (asset, kind, path, domain, bytes) in &authored {
        catalog.assets.insert(
            *asset,
            db::AssetRecord {
                id: *asset,
                kind: kind.clone(),
                path: db::AssetPath::new(path.to_string()).unwrap(),
                display_name: path.to_string(),
                tags: Default::default(),
                current_revision: None,
                created_at: catalog.created_at,
                updated_at: catalog.updated_at,
            },
        );
        let key = FrozenAssetKey {
            asset: *asset,
            pinned: None,
        };
        floating.insert(*asset, key);
        assets.insert(
            key,
            FrozenRunAsset {
                key,
                path: db::AssetPath::new(path.to_string()).unwrap(),
                kind: kind.clone(),
                domain: domain.to_string(),
                saved_revision: None,
                author_revision: Some(4),
                dirty: true,
                fingerprint: db::BlobId::for_bytes(bytes),
                bytes: Arc::new(bytes.clone()),
                references: vec![],
                blobs: Default::default(),
            },
        );
    }
    for (asset, doc, kind, path) in published {
        let bytes = doc.encode().unwrap();
        let revision = ids.generate();
        let hash = db::BlobId::for_bytes(&bytes);
        let mut roles = vec![db::BlobReference {
            role: "content".into(),
            blob: hash,
            len: bytes.len() as u64,
        }];
        if asset == model_id {
            roles.push(db::BlobReference {
                role: "geometry".into(),
                blob: db::BlobId::for_bytes(&geometry),
                len: geometry.len() as u64,
            });
        }
        for role in &roles {
            let data = if role.role == "content" {
                &bytes
            } else {
                &geometry
            };
            let hex = role.blob.hex();
            storage
                .write_atomic(
                    &VirtualPath::new(
                        StorageScheme::Project,
                        format!(".cell/objects/{}/{}", &hex[..2], hex),
                    )
                    .unwrap(),
                    data,
                    &OperationContext::default(),
                )
                .unwrap();
        }
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind: kind.clone(),
                path: db::AssetPath::new(path).unwrap(),
                display_name: path.into(),
                tags: Default::default(),
                current_revision: Some(revision),
                created_at: catalog.created_at,
                updated_at: catalog.updated_at,
            },
        );
        catalog.revisions.insert(
            revision,
            db::AssetRevision {
                id: revision,
                asset_id: asset,
                parent: None,
                author: principal.principal(),
                created_at: catalog.created_at,
                message: "Published fixture".into(),
                blobs: roles.clone(),
            },
        );
        let key = FrozenAssetKey {
            asset,
            pinned: Some(revision),
        };
        floating.insert(asset, key);
        assets.insert(
            key,
            FrozenRunAsset {
                key,
                path: db::AssetPath::new(path).unwrap(),
                kind,
                domain: "cell.3d".into(),
                saved_revision: Some(revision),
                author_revision: None,
                dirty: false,
                bytes: Arc::new(bytes),
                fingerprint: hash,
                references: vec![],
                blobs: roles
                    .into_iter()
                    .map(|role| {
                        (
                            role.role,
                            FrozenBlob {
                                hash: role.blob,
                                bytes: role.len,
                            },
                        )
                    })
                    .collect(),
            },
        );
    }
    let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
    for (asset, _, _, domain, bytes) in authored {
        state.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: domain.into(),
                revision: 4,
                bytes: Arc::new(bytes).into(),
                dirty: true,
            },
        );
    }
    let mut session = Session::create(
        storage,
        state,
        ProjectAccessMode::Writable,
        SequenceIdGenerator::new(78_900_000),
        Default::default(),
    )
    .await
    .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::SceneProjectAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::PrefabProjectAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(scene_editor::ThreeDResourceAdapter::new()))
        .unwrap();
    session
        .register_domain_adapter(Arc::new(ui_editor::UiProjectAdapter::new()))
        .unwrap();
    if let Some(mutate) = mutate {
        // The original formal fixture is valid before introducing a navigation
        // cycle. Save the target Scene normally, then author the UI relation.
        let save = session
            .execute(&ProjectCommandRequest {
                command_id: ids.generate(),
                expected_revision: session.revision(),
                principal: principal.clone(),
                label: "Save navigation target Scene".into(),
                merge_key: None,
                dry_run: false,
                command: ProjectCommand::CommitWorkingCopy {
                    asset: scene_id,
                    message: "Navigation Scene saved baseline".into(),
                },
            })
            .await;
        assert_eq!(
            save.status,
            ProjectCommandStatus::Applied,
            "save Scene: {save:?}"
        );
        let mut requested_scene = scene.clone();
        let mut requested_ui = panel.doc.clone();
        mutate(&mut requested_scene, &mut requested_ui, &mut ids, scene_id);
        assert_eq!(
            requested_scene, scene,
            "navigation fixture does not replace Scene author body"
        );
        assert!(
            requested_ui
                .attachment
                .as_ref()
                .unwrap()
                .slot
                .resources
                .values()
                .any(|resource| resource.asset == scene_id)
        );
        author_navigation(&mut session, &principal, panel_id, scene_id).await;
        panel.doc = read_ui(&session, panel_id);
    }
    for (asset, copy) in &session.state().working_copies {
        let key = FrozenAssetKey {
            asset: *asset,
            pinned: None,
        };
        if let Some(frozen) = assets.get_mut(&key) {
            frozen.bytes = Arc::new(copy.bytes.to_vec());
            frozen.fingerprint = db::BlobId::for_bytes(&copy.bytes);
            frozen.author_revision = Some(copy.revision);
            frozen.dirty = copy.dirty;
            frozen.saved_revision = session.state().catalog.assets[asset].current_revision;
        }
    }
    let frozen = Arc::new(FrozenRunInput {
        project,
        project_revision: session.revision(),
        root: FrozenAssetKey {
            asset: scene_id,
            pinned: None,
        },
        policy: RunReadPolicy::ConfirmedAuthor,
        assets,
        floating,
        fingerprint: db::BlobId::for_bytes(b"two engines immutable closure"),
        payload_bytes_limit: 128 * 1024 * 1024,
        author_cursor: None,
    });
    let mut prepared = prepare_run(frozen, &blueprint::builtin_operation_specs()).unwrap();
    let port = Port {
        session: &session,
        principal: &principal,
        manifest: db::ProjectManifest::new(project, "EngineControl integration"),
    };
    let scene_keys: Vec<_> = prepared
        .frozen
        .assets
        .keys()
        .filter(|key| {
            matches!(
                prepared.frozen.assets[key].kind,
                db::AssetKind::Scene | db::AssetKind::Prefab
            )
        })
        .copied()
        .collect();
    for key in scene_keys {
        prepared.scenes.insert(
            key,
            Arc::new(
                prepare_scene(&prepared.frozen, &port, key, OperationContext::default())
                    .await
                    .unwrap(),
            ),
        );
    }
    Fixture {
        session,
        prepared: Arc::new(prepared),
        panel,
    }
}
fn read_ui(session: &Session, asset: db::AssetId) -> ui_editor::layout_document::LayoutDocument {
    ui_editor::UiProjectAdapter::new()
        .decode_layout(&session.state().working_copies[&asset].bytes)
        .unwrap()
}
async fn semantic(
    session: &mut Session,
    principal: &PrincipalContext,
    asset: db::AssetId,
    target: cell_semantics::SemanticRef,
    operation: &str,
    arguments: BTreeMap<cell_semantics::SemanticName, cell_semantics::SemanticValue>,
) {
    let result = session
        .execute(&ProjectCommandRequest {
            command_id: cell_id::SystemIdGenerator.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: format!("Author navigation: {operation}"),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::ApplySemanticAction {
                asset,
                request: cell_semantics::SemanticActionRequest {
                    request_id: cell_id::SystemIdGenerator.generate(),
                    target,
                    operation: operation.parse().unwrap(),
                    arguments,
                    expected_revision: Some(session.state().working_copies[&asset].revision),
                    dry_run: false,
                },
            },
        })
        .await;
    assert_eq!(
        result.status,
        ProjectCommandStatus::Applied,
        "{operation}: {result:?}"
    );
}
async fn graph_edit(
    session: &mut Session,
    principal: &PrincipalContext,
    asset: db::AssetId,
    graph: GraphId,
    kind: BlueprintEditKind,
) {
    let ui = read_ui(session, asset);
    let def = &ui.attachment.as_ref().unwrap().inline_definition().unwrap();
    let editor =
        BlueprintEditor::from_graph_data(&def.graphs.iter().find(|g| g.id == graph).unwrap().data)
            .unwrap();
    let plan = author_commands::BlueprintAuthorPlan::from_kind_for_graph(
        asset,
        GraphTarget::Definition {
            definition: def.id,
            graph,
        },
        &editor,
        kind,
    )
    .unwrap()
    .unwrap();
    semantic(
        session,
        principal,
        asset,
        plan.target,
        plan.operation,
        plan.arguments,
    )
    .await;
}
async fn author_navigation(
    session: &mut Session,
    principal: &PrincipalContext,
    asset: db::AssetId,
    scene: db::AssetId,
) {
    use cell_semantics::SemanticValue as V;
    let name = |s: &str| s.parse().unwrap();
    let ui = read_ui(session, asset);
    let def = &ui.attachment.as_ref().unwrap().inline_definition().unwrap();
    let play = def
        .bindings
        .iter()
        .find(|binding| binding.name == "Play")
        .unwrap()
        .id;
    let handler = def
        .handlers
        .iter()
        .find(|handler| handler.target == Some(play))
        .unwrap();
    let graph = handler.graph;
    let entry = handler.entry;
    let definition = def.id;
    let data = &def.graph(graph).unwrap();
    let calls: Vec<_> = data
        .nodes
        .iter()
        .filter(|node| {
            node.template == NodeTemplate::PublicCall
                && data
                    .connections
                    .iter()
                    .any(|edge| edge.from_node == entry && edge.to_node == node.id)
        })
        .map(|node| node.id)
        .collect();
    for node in calls {
        graph_edit(
            session,
            principal,
            asset,
            graph,
            BlueprintEditKind::Delete { node },
        )
        .await;
    }
    semantic(
        session,
        principal,
        asset,
        behavior::definition_ref(asset.into_raw(), definition),
        "behavior.binding_create",
        BTreeMap::from([
            (name("behavior.kind"), V::Text("resource".into())),
            (name("behavior.name"), V::Text("NavigationScene".into())),
        ]),
    )
    .await;
    let ui = read_ui(session, asset);
    let binding = ui
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap()
        .bindings
        .iter()
        .find(|b| b.name == "NavigationScene")
        .unwrap()
        .id;
    semantic(
        session,
        principal,
        asset,
        behavior::member_ref(asset.into_raw(), definition, "bindings", binding),
        "behavior.resource_bind",
        BTreeMap::from([(
            name("behavior.resource"),
            V::Object(BTreeMap::from([
                (name("behavior.asset"), V::Text(scene.to_string())),
                (name("behavior.expected_kind"), V::Text("scene".into())),
            ])),
        )]),
    )
    .await;
    let mut created = Vec::new();
    for template in [NodeTemplate::GetBinding, NodeTemplate::HostTask] {
        let previous: Vec<_> = read_ui(session, asset)
            .attachment
            .as_ref()
            .map(crate::run_compile::test_support::inline_owned)
            .unwrap()
            .definition
            .graphs
            .iter()
            .find(|g| g.id == graph)
            .unwrap()
            .data
            .nodes
            .iter()
            .map(|n| n.id)
            .collect();
        graph_edit(
            session,
            principal,
            asset,
            graph,
            BlueprintEditKind::Create {
                template,
                position: math::Vec2::ZERO,
            },
        )
        .await;
        let ui = read_ui(session, asset);
        let g = ui
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap()
            .graphs
            .iter()
            .find(|g| g.id == graph)
            .unwrap();
        let node = g
            .data
            .nodes
            .iter()
            .find(|n| !previous.contains(&n.id))
            .unwrap()
            .id;
        let (property, value) = if template == NodeTemplate::GetBinding {
            (
                "blueprint.symbol",
                V::Reference(Box::new(behavior::member_ref(
                    asset.into_raw(),
                    definition,
                    "bindings",
                    binding,
                ))),
            )
        } else {
            (
                "blueprint.host_signature",
                V::Object(BTreeMap::from([
                    (
                        name("blueprint.host_operation"),
                        V::Text("scene.replace".into()),
                    ),
                    (name("blueprint.host_version"), V::Integer(1)),
                ])),
            )
        };
        graph_edit(
            session,
            principal,
            asset,
            graph,
            BlueprintEditKind::SetProperty {
                node,
                name: property.into(),
                value,
            },
        )
        .await;
        created.push(node);
    }
    for (from, out, to, input) in [
        (entry, "then", created[1], "exec"),
        (created[0], "out", created[1], "resource"),
    ] {
        let ui = read_ui(session, asset);
        let g = &ui
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap()
            .graphs
            .iter()
            .find(|g| g.id == graph)
            .unwrap()
            .data;
        let pin = |id, key: &str| {
            let node = g.nodes.iter().find(|n| n.id == id).unwrap();
            (0..node.pin_count())
                .find(|i| node.pin(*i).unwrap().id.as_ref() == key)
                .map(|i| node.pins[i])
                .unwrap_or_else(|| panic!("missing {key} in {:?}", node.template))
        };
        let from_pin = pin(from, out);
        let to_pin = pin(to, input);
        graph_edit(
            session,
            principal,
            asset,
            graph,
            BlueprintEditKind::Connect {
                from_node: from,
                from_pin,
                to_node: to,
                to_pin,
            },
        )
        .await;
    }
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
fn click(
    run: &mut ApplicationRun,
    host: &mut ApplicationRuntimeHost,
    owner: blueprint::OwnerHandle,
    node: ui_editor::UiNodeId,
) {
    let driver = host.driver(owner).unwrap();
    let widget = driver.widget_for(node).unwrap();
    let point = driver
        .scene()
        .with_widget(widget, |widget| {
            let b = widget.bounds();
            (b.min + b.max) * 0.5
        })
        .unwrap();
    for pressed in [true, false] {
        let lease = host.input_lease(owner).unwrap();
        host.update_with_lease(
            run.session_mut(),
            math::Vec2::new(400., 400.),
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: point,
                    pressed,
                    released: !pressed,
                }),
                pointer_pressed: pressed,
                window_focused: Some(true),
                ..Default::default()
            },
            None,
            lease,
        )
        .unwrap();
    }
    settle(run, host);
}
#[test]
fn formal_scene_prefab_and_ui_output_keeps_host_origins_after_stop() {
    use crate::output_service::OutputOrigin;
    use blueprint::RuntimeMessageChannel;
    use cell_runtime::OwnerKind;

    pollster::block_on(async {
        let fixture = fixture_with_mutator_and_output(None, true).await;
        let asset_of_kind = |kind: db::AssetKind| {
            fixture
                .prepared
                .frozen
                .assets
                .values()
                .find(|asset| asset.kind == kind)
                .unwrap()
                .key
                .asset
        };
        let scene_asset = asset_of_kind(db::AssetKind::Scene);
        let prefab_asset = asset_of_kind(db::AssetKind::Prefab);
        let ui_asset = asset_of_kind(db::AssetKind::Custom("ui".into()));
        let ui = RuntimeUiHost::new(
            fixture.prepared.clone(),
            eui::WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::default(),
        );
        let mut host = ApplicationRuntimeHost::new(fixture.prepared.clone(), ui).unwrap();
        for region in ["left", "right"] {
            host.set_region_size(region, math::Vec2::new(400., 400.))
                .unwrap();
        }
        let mut run = ApplicationRun::start(fixture.prepared, &mut host).unwrap();
        settle(&mut run, &mut host);
        assert!(run.observe().diagnostics.is_empty());
        let owners = run.session().observe_owners();
        for (kind, expected) in [
            (OwnerKind::Scene, 1),
            (OwnerKind::Prefab, 2),
            (OwnerKind::Ui, 2),
        ] {
            assert_eq!(
                owners.iter().filter(|owner| owner.kind == kind).count(),
                expected
            );
        }
        let host_assets = owners
            .into_iter()
            .filter_map(|owner| {
                let expected = match owner.kind {
                    OwnerKind::Application | OwnerKind::Blueprint => return None,
                    OwnerKind::Scene => (OutputOrigin::Scene, scene_asset, "SCENE_OUTPUT"),
                    OwnerKind::Prefab => (OutputOrigin::Scene, prefab_asset, "PREFAB_OUTPUT"),
                    OwnerKind::Ui => (OutputOrigin::Ui, ui_asset, "UI_OUTPUT"),
                };
                Some((owner.handle, expected))
            })
            .collect::<BTreeMap<_, _>>();
        // Drain only after closing: static Prefab records and their parent Scene
        // state have both gone away, including the records that produced cleanup output.
        run.stop(&mut host);
        assert!(run.session().observe_owners().is_empty());
        assert!(host.owner_metadata().is_empty());
        assert!(run.observe().diagnostics.is_empty());
        let outputs = host.take_outputs();
        assert_eq!(outputs.len(), 10);
        for (owner, (origin, asset, prefix)) in host_assets {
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
            assert_eq!(messages.len(), 2, "{prefix}");
            assert_eq!(messages[0].message.text, format!("{prefix}_READY"));
            assert_eq!(messages[1].message.text, format!("{prefix}_CLOSED"));
            for output in messages {
                assert_eq!(output.message.channel, RuntimeMessageChannel::Console);
                assert_eq!(output.origin.origin, origin);
                assert_eq!(output.origin.asset, Some(asset));
                assert_eq!(output.origin.display_name, display_name);
                assert_eq!(output.message.source.owner.resource, asset.into_raw());
            }
        }
        assert!(host.take_outputs().is_empty());
    });
}

#[test]
fn formal_scene_ready_ui_public_calls_control_two_engine_instances_and_preserve_author_head() {
    pollster::block_on(async {
        let f = fixture().await;
        let before = serde_json::to_vec(f.session.state()).unwrap();
        let history = f.session.history_state();
        let revision = f.session.revision();
        let ui = RuntimeUiHost::new(
            f.prepared.clone(),
            eui::WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::dark(),
        );
        let mut host = ApplicationRuntimeHost::new(f.prepared.clone(), ui).unwrap();
        host.set_region_size("left", math::Vec2::new(400., 400.))
            .unwrap();
        host.set_region_size("right", math::Vec2::new(400., 400.))
            .unwrap();
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        settle(&mut run, &mut host);
        let regions = host.renderables();
        assert_eq!(
            regions.len(),
            2,
            "{:?}",
            (host.logs().collect::<Vec<_>>(), run.observe())
        );
        let a = regions.iter().find(|r| r.region == "left").unwrap().owner;
        let b = regions.iter().find(|r| r.region == "right").unwrap().owner;
        let (ai, bi) = (
            host.behavior_instance(a).unwrap().unwrap(),
            host.behavior_instance(b).unwrap().unwrap(),
        );
        let target_a = run
            .session()
            .variable(ai, f.panel.target_var)
            .unwrap()
            .clone();
        let target_b = run
            .session()
            .variable(bi, f.panel.target_var)
            .unwrap()
            .clone();
        assert_ne!(target_a, target_b);
        assert_eq!(
            host.logs()
                .filter(|line| line.contains("ENGINE_READY"))
                .count(),
            2
        );
        assert_eq!(
            host.logs()
                .filter(|line| line.contains("SCENE_READY"))
                .count(),
            1
        );
        click(&mut run, &mut host, a, f.panel.buttons["Play"]);
        host.scene_host.advance(run.session(), 0.1).unwrap();
        click(&mut run, &mut host, a, f.panel.buttons["Phase"]);
        click(&mut run, &mut host, b, f.panel.buttons["Phase"]);
        let phase = |run: &ApplicationRun, instance| {
            run.session()
                .variable(instance, f.panel.phase_var)
                .unwrap()
                .as_f64()
                .unwrap()
        };
        assert!((phase(&run, ai) - 0.1).abs() < 1e-6);
        assert_eq!(phase(&run, bi), 0.);
        click(&mut run, &mut host, a, f.panel.buttons["Pause"]);
        host.scene_host.advance(run.session(), 0.4).unwrap();
        click(&mut run, &mut host, a, f.panel.buttons["Phase"]);
        assert!((phase(&run, ai) - 0.1).abs() < 1e-6);
        click(&mut run, &mut host, a, f.panel.buttons["Seek"]);
        click(&mut run, &mut host, a, f.panel.buttons["Phase"]);
        assert!((phase(&run, ai) - 0.25).abs() < 1e-6);
        click(&mut run, &mut host, a, f.panel.buttons["Speed"]);
        click(&mut run, &mut host, a, f.panel.buttons["Play"]);
        host.scene_host.advance(run.session(), 0.1).unwrap();
        click(&mut run, &mut host, a, f.panel.buttons["Phase"]);
        assert!((phase(&run, ai) - 0.2).abs() < 1e-6);
        click(&mut run, &mut host, b, f.panel.buttons["Phase"]);
        assert_eq!(phase(&run, bi), 0.);
        run.stop(&mut host);
        assert_eq!(
            host.logs()
                .filter(|line| line.contains("ENGINE_CLOSED"))
                .count(),
            2
        );
        assert_eq!(
            host.logs()
                .filter(|line| line.contains("SCENE_CLOSED"))
                .count(),
            1
        );
        assert_eq!(serde_json::to_vec(f.session.state()).unwrap(), before);
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.history_state(), history);
    });
}

#[test]
fn debug_scene_ready_ui_create_install_resumes_without_paused_host_gate() {
    use blueprint::DebugCommand;
    use cell_runtime::{DebugTargetState, HostDispatcher, RunState};

    pollster::block_on(async {
        let fixture = fixture().await;
        let ui = RuntimeUiHost::new(
            fixture.prepared.clone(),
            eui::WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::dark(),
        );
        let mut host = ApplicationRuntimeHost::new(fixture.prepared.clone(), ui).unwrap();
        for region in ["left", "right"] {
            host.set_region_size(region, math::Vec2::new(400., 400.))
                .unwrap();
        }
        let mut run = ApplicationRun::start(fixture.prepared, &mut host).unwrap();
        let lease = run.debug_on_start(77, &mut host).unwrap().unwrap();
        host.synchronize_gate(RunState::Paused).unwrap();
        for instance in run
            .session()
            .observe_owners()
            .into_iter()
            .flat_map(|owner| owner.instances)
        {
            if instance != lease.scope.instance {
                run.session_mut()
                    .set_debug_policy(instance, Default::default())
                    .unwrap();
            }
        }
        let lease = run.session().debug_selection().unwrap();
        let report = run
            .session_mut()
            .debug_control(&lease, DebugCommand::StepInto, &mut host)
            .unwrap();
        assert!(matches!(report.state, DebugTargetState::Paused));
        let lease = report.lease.unwrap();
        let cursor = run
            .session()
            .debug_targets(16)
            .unwrap()
            .into_iter()
            .find(|target| target.scope == lease.scope)
            .and_then(|target| target.cursor)
            .unwrap();
        assert_eq!(cursor.ordinal, 2, "expected the UI.create boundary");
        let report = run
            .session_mut()
            .debug_control(&lease, DebugCommand::StepOver, &mut host)
            .unwrap();
        assert!(matches!(report.state, DebugTargetState::Waiting));
        let permit = report
            .install
            .expect("UI.create must have an exact install permit");
        let identity = permit.identity().clone();
        assert!(host.debug_install_ready(run.session(), &identity).unwrap());
        run.session_mut()
            .with_debug_install(permit, |session| {
                host.pump_debug_install(session, &identity)
                    .map_err(cell_runtime::RuntimeError::host_failure)
            })
            .unwrap();
        assert_eq!(run.observe().state, RunState::Paused);
        assert_eq!(host.renderables().len(), 0);
        let resource = host
            .input
            .resources
            .iter()
            .copied()
            .find(|resource| resource.kind == blueprint::ResourceKind::Ui)
            .unwrap();
        let create_args =
            || BTreeMap::from([("resource".into(), blueprint::Value::Resource(resource))]);
        assert_eq!(
            host.begin_task(&identity.scope, &identity.call, H::UiCreate, create_args(),)
                .unwrap_err(),
            "UiHost.Paused"
        );
        let lease = run.session().debug_selection().unwrap();
        let report = run
            .session_mut()
            .debug_control(&lease, DebugCommand::StepOut, &mut host)
            .unwrap();
        assert!(matches!(report.state, DebugTargetState::Waiting));
        let lease = report.lease.unwrap();
        run.session_mut()
            .debug_control(&lease, DebugCommand::Continue, &mut host)
            .unwrap();
        assert_eq!(run.observe().state, RunState::Running);
        host.pump(run.session_mut()).unwrap();
        let ticket = host
            .begin_task(&identity.scope, &identity.call, H::UiCreate, create_args())
            .unwrap();
        host.cancel_task(&identity.scope, ticket);
        for _ in 0..3 {
            if run.observe().state != RunState::Running {
                break;
            }
            run.tick(Duration::ZERO, &mut host).unwrap();
            host.pump(run.session_mut()).unwrap();
        }
        assert!(
            run.observe()
                .diagnostics
                .iter()
                .all(|diagnostic| !diagnostic.message.contains("UiHost.Paused")),
            "{:?}",
            run.observe()
        );
        run.stop(&mut host);
    });
}
