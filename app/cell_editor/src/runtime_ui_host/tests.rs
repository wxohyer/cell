use super::*;
use crate::{
    application_run::ApplicationRun,
    run_compile::prepare_run,
    run_input::{FrozenRunInput, RunReadPolicy},
};
use blueprint_editor::{GraphTarget, NodeId, NodeProperty, NodeTemplate as T, VariableId};
use cell_id::SequenceIdGenerator;
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::*;
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use db::{AssetKind, BlobId, ResourceCatalog};
use std::time::Duration;
use ui_editor::{
    UiProjectAdapter,
    author_commands::{UiAuthorCommandPlan, UiPropertyEdit},
};

struct Fixture {
    session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    principal: PrincipalContext,
    asset: db::AssetId,
    button: UiNodeId,
    label: UiNodeId,
    input: UiNodeId,
    counter: VariableId,
    prepared: Arc<PreparedRunInput>,
}
fn name(value: &str) -> SemanticName {
    value.parse().unwrap()
}
fn widget_ref(asset: db::AssetId, node: UiNodeId) -> SemanticRef {
    SemanticRef::document_path(
        name("ui.widget"),
        asset.into_raw(),
        SemanticPath::new(format!("ui/widget/{node}")).unwrap(),
    )
}
async fn execute(
    session: &mut ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    principal: &PrincipalContext,
    command: ProjectCommand,
) {
    let request = ProjectCommandRequest {
        command_id: SystemIdGenerator.generate(),
        expected_revision: session.revision(),
        principal: principal.clone(),
        label: "runtime UI fixture author command".into(),
        merge_key: None,
        dry_run: false,
        command,
    };
    let result = session.execute(&request).await;
    assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
}
async fn author(
    session: &mut ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    principal: &PrincipalContext,
    asset: db::AssetId,
    target: SemanticRef,
    operation: &str,
    args: BTreeMap<SemanticName, SemanticValue>,
) {
    let revision = session
        .state()
        .working_copies
        .get(&asset)
        .map_or(0, |copy| copy.revision);
    execute(
        session,
        principal,
        ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: SystemIdGenerator.generate(),
                target,
                operation: name(operation),
                arguments: args,
                expected_revision: Some(revision),
                dry_run: false,
            },
        },
    )
    .await;
}
fn frozen(
    session: &ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    asset: db::AssetId,
) -> Arc<PreparedRunInput> {
    let copy = &session.state().working_copies[&asset];
    let project = session.state().catalog.project_id;
    let fingerprint = BlobId::for_bytes(&copy.bytes);
    let key = FrozenAssetKey {
        asset,
        pinned: None,
    };
    let input = FrozenRunInput {
        project,
        project_revision: session.revision(),
        root: key,
        policy: RunReadPolicy::ConfirmedAuthor,
        assets: BTreeMap::from([(
            key,
            FrozenRunAsset {
                key,
                path: db::AssetPath::new("UI/Counter.eui").unwrap(),
                kind: AssetKind::Custom("ui".into()),
                domain: "cell.ui".into(),
                saved_revision: session.state().catalog.assets[&asset].current_revision,
                author_revision: Some(copy.revision),
                dirty: copy.dirty,
                bytes: Arc::new(copy.bytes.to_vec()),
                fingerprint,
                references: vec![],
                blobs: Default::default(),
            },
        )]),
        fingerprint,
        floating: Default::default(),
        payload_bytes_limit: 128 * 1024 * 1024,
        author_cursor: None,
    };
    Arc::new(prepare_run(Arc::new(input), &blueprint::builtin_operation_specs()).unwrap())
}
fn document(
    session: &ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    asset: db::AssetId,
) -> ui_editor::layout_document::LayoutDocument {
    UiProjectAdapter::new()
        .decode_layout(&session.state().working_copies[&asset].bytes)
        .unwrap()
}
async fn create_node(
    session: &mut ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    principal: &PrincipalContext,
    asset: db::AssetId,
    target: GraphTarget,
    template: T,
) -> NodeId {
    let before = document(session, asset);
    let definition = blueprint_editor::BlueprintNodeRegistry::new()
        .definition(template)
        .kind
        .to_string();
    author(
        session,
        principal,
        asset,
        blueprint_editor::graph_semantic_ref(asset.into_raw(), target),
        "blueprint.node_create",
        [
            (name("blueprint.node_kind"), SemanticValue::Text(definition)),
            (name("blueprint.position_x"), SemanticValue::Number(0.)),
            (name("blueprint.position_y"), SemanticValue::Number(0.)),
        ]
        .into(),
    )
    .await;
    let GraphTarget::Definition { graph, .. } = target;
    let before: Vec<_> = before
        .attachment
        .as_ref()
        .map(crate::run_compile::test_support::inline_owned)
        .unwrap()
        .definition
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .map(|n| n.id)
        .collect();
    document(session, asset)
        .attachment
        .as_ref()
        .map(crate::run_compile::test_support::inline_owned)
        .unwrap()
        .definition
        .graph(graph)
        .unwrap()
        .nodes
        .iter()
        .find(|n| !before.contains(&n.id))
        .unwrap()
        .id
}
async fn property(
    session: &mut ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    principal: &PrincipalContext,
    asset: db::AssetId,
    target: GraphTarget,
    node: NodeId,
    field: &str,
    value: SemanticValue,
) {
    author(
        session,
        principal,
        asset,
        blueprint_editor::node_semantic_ref(asset.into_raw(), target, node),
        "blueprint.property_set",
        [
            (
                name("blueprint.property_name"),
                SemanticValue::Text(field.into()),
            ),
            (name("blueprint.property_value"), value),
        ]
        .into(),
    )
    .await;
}
async fn connect(
    session: &mut ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    principal: &PrincipalContext,
    asset: db::AssetId,
    target: GraphTarget,
    from: (NodeId, &str),
    to: (NodeId, &str),
) {
    let (from, out) = from;
    let (to, input) = to;
    let GraphTarget::Definition { graph, .. } = target;
    let data = document(session, asset)
        .attachment
        .as_ref()
        .map(crate::run_compile::test_support::inline_owned)
        .unwrap()
        .definition
        .graph(graph)
        .unwrap()
        .clone();
    let pin = |node, key: &str| {
        let n = data.nodes.iter().find(|n| n.id == node).unwrap();
        (0..n.pin_count())
            .find(|i| n.pin(*i).unwrap().id.as_ref() == key)
            .map(|i| n.pins[i])
            .unwrap()
    };
    let from_pin = pin(from, out);
    let to_pin = pin(to, input);
    author(
        session,
        principal,
        asset,
        blueprint_editor::pin_semantic_ref(asset.into_raw(), target, from, from_pin),
        "blueprint.pin_connect",
        [(
            name("blueprint.target_pin"),
            SemanticValue::Reference(Box::new(blueprint_editor::pin_semantic_ref(
                asset.into_raw(),
                target,
                to,
                to_pin,
            ))),
        )]
        .into(),
    )
    .await;
}
impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(18_000_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "runtime UI");
        let scope = "project"
            .parse::<cell_permission::ScopePath>()
            .unwrap()
            .child(project.to_string())
            .unwrap();
        for capability in [
            "asset.view",
            "project.checkpoint",
            "project.resource.create",
            "project.domain.edit",
            "project.domain.commit",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            ProjectResourceState::new(catalog, Default::default()).unwrap(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(19_000_000),
            Default::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
            .unwrap();
        execute(
            &mut session,
            &principal,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Counter.eui".into(),
                kind: AssetKind::Custom("ui".into()),
            },
        )
        .await;
        let asset = *session.state().catalog.assets.keys().next().unwrap();
        let root = UiProjectAdapter::initial_root(asset);
        for kind in ["button", "label", "text_input"] {
            author(
                &mut session,
                &principal,
                asset,
                widget_ref(asset, root),
                "ui.widget_create",
                [(name("ui.widget_kind"), SemanticValue::Text(kind.into()))].into(),
            )
            .await;
        }
        let doc = document(&session, asset);
        let children = doc.nodes[&root]
            .children
            .iter()
            .map(|c| c.child)
            .collect::<Vec<_>>();
        let (button, label, input) = (children[0], children[1], children[2]);
        let plan = UiAuthorCommandPlan::properties_set(
            Some(asset),
            vec![
                UiPropertyEdit {
                    node: button,
                    property: "text".into(),
                    value: SemanticValue::Text("Add".into()),
                },
                UiPropertyEdit {
                    node: label,
                    property: "text".into(),
                    value: SemanticValue::Text("0".into()),
                },
            ],
        )
        .unwrap();
        author(
            &mut session,
            &principal,
            asset,
            widget_ref(asset, plan.target),
            plan.operation,
            plan.arguments,
        )
        .await;
        author(
            &mut session,
            &principal,
            asset,
            blueprint_editor::behavior::behavior_owner_ref(asset.into_raw()),
            "behavior.event_handler_ensure",
            [
                (
                    name("behavior.host_event"),
                    SemanticValue::Text("ui.activate".into()),
                ),
                (
                    name("behavior.target"),
                    SemanticValue::Reference(Box::new(widget_ref(asset, button))),
                ),
            ]
            .into(),
        )
        .await;
        let behavior = document(&session, asset)
            .attachment
            .as_ref()
            .map(crate::run_compile::test_support::inline_owned)
            .unwrap();
        let def = behavior.definition.id;
        let handler = behavior.definition.handlers[0].clone();
        let target = GraphTarget::Definition {
            definition: def,
            graph: handler.graph,
        };
        let definition_ref = blueprint_editor::behavior::definition_ref(asset.into_raw(), def);
        author(
            &mut session,
            &principal,
            asset,
            definition_ref.clone(),
            "behavior.variable_create",
            [
                (name("behavior.name"), SemanticValue::Text("counter".into())),
                (name("behavior.type"), SemanticValue::Text("number".into())),
            ]
            .into(),
        )
        .await;
        let counter = document(&session, asset)
            .attachment
            .as_ref()
            .map(crate::run_compile::test_support::inline_owned)
            .unwrap()
            .definition
            .variables[0]
            .id;
        author(
            &mut session,
            &principal,
            asset,
            definition_ref,
            "behavior.binding_create",
            [
                (name("behavior.name"), SemanticValue::Text("label".into())),
                (
                    name("behavior.kind"),
                    SemanticValue::Text("local_target".into()),
                ),
            ]
            .into(),
        )
        .await;
        let label_binding = document(&session, asset)
            .attachment
            .as_ref()
            .map(crate::run_compile::test_support::inline_owned)
            .unwrap()
            .definition
            .bindings
            .iter()
            .find(|b| b.name == "label")
            .unwrap()
            .id;
        let binding_ref = blueprint_editor::behavior::member_ref(
            asset.into_raw(),
            def,
            "bindings",
            label_binding,
        );
        author(
            &mut session,
            &principal,
            asset,
            binding_ref.clone(),
            "behavior.local_bind",
            [(
                name("behavior.target"),
                SemanticValue::Reference(Box::new(widget_ref(asset, label))),
            )]
            .into(),
        )
        .await;
        let mut nodes = Vec::new();
        for template in [
            T::GetVariable,
            T::SetVariable,
            T::Float,
            T::Add,
            T::GetBinding,
            T::HostCommand,
            T::Convert,
        ] {
            nodes.push(create_node(&mut session, &principal, asset, target, template).await);
        }
        let (get, set, one, add, label_node, write, convert) = (
            nodes[0], nodes[1], nodes[2], nodes[3], nodes[4], nodes[5], nodes[6],
        );
        let variable_ref =
            blueprint_editor::behavior::member_ref(asset.into_raw(), def, "variables", counter);
        for node in [get, set] {
            property(
                &mut session,
                &principal,
                asset,
                target,
                node,
                "blueprint.symbol",
                SemanticValue::Reference(Box::new(variable_ref.clone())),
            )
            .await;
        }
        property(
            &mut session,
            &principal,
            asset,
            target,
            label_node,
            "blueprint.symbol",
            SemanticValue::Reference(Box::new(binding_ref)),
        )
        .await;
        property(
            &mut session,
            &principal,
            asset,
            target,
            convert,
            "blueprint.conversion_type",
            SemanticValue::Text("string".into()),
        )
        .await;
        property(
            &mut session,
            &principal,
            asset,
            target,
            write,
            "blueprint.host_signature",
            SemanticValue::Object(
                [
                    (
                        name("blueprint.host_operation"),
                        SemanticValue::Text("ui.set_text".into()),
                    ),
                    (name("blueprint.host_version"), SemanticValue::Integer(1)),
                ]
                .into(),
            ),
        )
        .await;
        for (a, out, b, input) in [
            (handler.entry, "then", set, "exec"),
            (set, "then", write, "exec"),
            (get, "out", add, "a"),
            (one, "value", add, "b"),
            (add, "result", set, "value"),
            (set, "out", convert, "value"),
            (convert, "out", write, "value"),
            (label_node, "out", write, "target"),
        ] {
            connect(
                &mut session,
                &principal,
                asset,
                target,
                (a, out),
                (b, input),
            )
            .await;
        }
        execute(&mut session, &principal, ProjectCommand::SaveAll).await;
        let prepared = frozen(&session, asset);
        Self {
            session,
            principal,
            asset,
            button,
            label,
            input,
            counter,
            prepared,
        }
    }
    fn host(&self) -> RuntimeUiHost {
        let mut host = RuntimeUiHost::new(
            self.prepared.clone(),
            WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            Theme::default(),
        );
        for region in ["main", "left", "right"] {
            host.set_region_size(region, Vec2::new(800., 600.)).unwrap();
        }
        host
    }
    fn baseline(
        &self,
    ) -> (
        ProjectRevision,
        ProjectResourceState,
        ProjectHistoryState,
        Vec<u8>,
    ) {
        (
            self.session.revision(),
            self.session.state().clone(),
            self.session.history_state(),
            self.session
                .storage()
                .read(
                    &VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap(),
                    &OperationContext::default(),
                )
                .unwrap(),
        )
    }
}
fn scope(owner: OwnerHandle, instance: InstanceHandle) -> InvocationScope {
    InvocationScope {
        run: owner.run,
        owner,
        instance,
        invocation: SystemIdGenerator.generate(),
        task: SystemIdGenerator.generate(),
    }
}
fn call(scope: &InvocationScope) -> EffectCallId {
    EffectCallId {
        invocation: scope.invocation,
        frame: SystemIdGenerator.generate(),
        node: "host test".into(),
        ordinal: 1,
    }
}
#[test]
fn runtime_ui_host_project_counter_three_a_zero_b_and_no_author_mutation() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.baseline();
        let mut host = f.host();
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let a = run.root_owner();
        let ia = run.root_instance().unwrap();
        let resource = frozen_reference(&f.prepared.frozen, f.asset, None).unwrap();
        let app = run.application_owner();
        let b = host
            .prepare_instance(run.session_mut(), app, resource, Default::default())
            .unwrap();
        host.mount_prepared(run.session_mut(), b, "right").unwrap();
        let ib = host.behavior_instance(b).unwrap().unwrap();
        host.driver_mut(a).unwrap().focus(f.button).unwrap();
        for _ in 0..3 {
            let lease = host.input_lease(a).unwrap();
            let frame = host
                .update_with_lease(
                    run.session_mut(),
                    Vec2::new(800., 600.),
                    UiInput {
                        activate: true,
                        window_focused: Some(true),
                        ..Default::default()
                    },
                    None,
                    lease,
                )
                .unwrap();
            assert_eq!(
                frame
                    .events
                    .iter()
                    .filter(|e| e.kind == RuntimeUiEventKind::Activated)
                    .count(),
                1
            );
            run.tick(Duration::from_millis(16), &mut host).unwrap();
        }
        assert_eq!(
            run.session().variable(ia, f.counter).unwrap(),
            Value::Float(3.)
        );
        assert_eq!(
            run.session().variable(ib, f.counter).unwrap(),
            Value::Float(0.)
        );
        assert_eq!(host.driver(a).unwrap().get_text(f.label).unwrap(), "3");
        assert_eq!(host.driver(b).unwrap().get_text(f.label).unwrap(), "0");
        assert_eq!(f.baseline(), before);
        let widget_b = host.widget_handle(b, f.label).unwrap();
        let caller = scope(a, ia);
        assert!(
            host.query(
                &caller,
                &call(&caller),
                HostOperation::UiGetText,
                [(
                    "target".into(),
                    Value::Handle(RuntimeHandle::Object(widget_b))
                )]
                .into()
            )
            .is_err()
        );
        assert_eq!(f.baseline(), before);
        run.stop(&mut host);
        assert!(host.renderables().is_empty());
    });
}
#[test]
fn runtime_ui_host_typed_get_set_is_silent_pause_blocks_edits_and_theme_resize_preserves_models() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.baseline();
        let mut host = f.host();
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let a = run.root_owner();
        let ia = run.root_instance().unwrap();
        let scope = scope(a, ia);
        let handle = host.widget_handle(a, f.input).unwrap();
        let target = Value::Handle(RuntimeHandle::Object(handle));
        host.command(
            &scope,
            &call(&scope),
            HostOperation::UiSetText,
            [
                ("target".into(), target.clone()),
                ("value".into(), Value::Text("typed".into())),
            ]
            .into(),
        )
        .unwrap();
        assert_eq!(
            host.query(
                &scope,
                &call(&scope),
                HostOperation::UiGetText,
                [("target".into(), target.clone())].into()
            )
            .unwrap()["value"],
            Value::Text("typed".into())
        );
        let frame = host.arrange(a, Vec2::new(800., 600.)).unwrap();
        assert!(frame.events.is_empty());
        host.command(
            &scope,
            &call(&scope),
            HostOperation::UiSetValue,
            [
                ("target".into(), target.clone()),
                ("value".into(), Value::Str("normalized".into())),
            ]
            .into(),
        )
        .unwrap();
        host.command(
            &scope,
            &call(&scope),
            HostOperation::UiSetVisible,
            [
                ("target".into(), target.clone()),
                ("value".into(), Value::Bool(false)),
            ]
            .into(),
        )
        .unwrap();
        assert!(!host.driver(a).unwrap().state().is_visible(f.input).unwrap());
        host.command(
            &scope,
            &call(&scope),
            HostOperation::UiSetVisible,
            [
                ("target".into(), target.clone()),
                ("value".into(), Value::Bool(true)),
            ]
            .into(),
        )
        .unwrap();
        host.command(
            &scope,
            &call(&scope),
            HostOperation::UiSetEnabled,
            [
                ("target".into(), target.clone()),
                ("value".into(), Value::Bool(false)),
            ]
            .into(),
        )
        .unwrap();
        assert!(!host.driver(a).unwrap().state().is_enabled(f.input).unwrap());
        host.command(
            &scope,
            &call(&scope),
            HostOperation::UiSetEnabled,
            [
                ("target".into(), target.clone()),
                ("value".into(), Value::Bool(true)),
            ]
            .into(),
        )
        .unwrap();
        host.command(
            &scope,
            &call(&scope),
            HostOperation::UiFocus,
            [("target".into(), target.clone())].into(),
        )
        .unwrap();
        let old = host.input_lease(a).unwrap();
        run.pause().unwrap();
        assert_eq!(
            host.update_with_lease(
                run.session_mut(),
                Vec2::new(800., 600.),
                UiInput {
                    text_edit: Some(eui::TextEditState {
                        insert: Some("must-not-apply".into()),
                        ..Default::default()
                    }),
                    window_focused: Some(true),
                    ..Default::default()
                },
                None,
                old
            )
            .err(),
            Some(RuntimeUiHostError::Paused)
        );
        assert_eq!(
            host.driver(a).unwrap().get_text(f.input).unwrap(),
            "normalized"
        );
        run.resume().unwrap();
        host.synchronize_gate(RunState::Running).unwrap();
        assert!(
            host.update_with_lease(
                run.session_mut(),
                Vec2::new(800., 600.),
                UiInput::default(),
                None,
                old
            )
            .is_err()
        );
        let theme = Theme {
            mode: eui::ThemeMode::Light,
            ..Default::default()
        };
        host.set_theme(theme).unwrap();
        host.set_region_size("main", Vec2::new(1200., 800.))
            .unwrap();
        host.arrange(a, Vec2::new(600., 400.)).unwrap();
        assert_eq!(
            host.driver(a).unwrap().get_text(f.input).unwrap(),
            "normalized"
        );
        assert_eq!(
            run.session().variable(ia, f.counter).unwrap(),
            Value::Float(0.)
        );
        assert_eq!(f.baseline(), before);
        run.stop(&mut host);
    });
}
#[test]
fn runtime_ui_host_region_busy_wrong_kind_and_foreign_scope_are_rejected_with_candidate_cleanup() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.baseline();
        let mut host = f.host();
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let a = run.root_owner();
        let ia = run.root_instance().unwrap();
        let parent = run.application_owner();
        let resource = frozen_reference(&f.prepared.frozen, f.asset, None).unwrap();
        let b = host
            .prepare_instance(run.session_mut(), parent, resource, Default::default())
            .unwrap();
        assert_eq!(
            host.mount_prepared(run.session_mut(), b, "main").err(),
            Some(RuntimeUiHostError::RegionBusy)
        );
        assert!(
            run.session()
                .validate_handle(RuntimeHandle::Owner(b))
                .is_err()
        );
        assert_eq!(host.renderables().len(), 1);
        let scope = scope(a, ia);
        assert!(
            host.command(
                &scope,
                &call(&scope),
                HostOperation::UiClose,
                [(
                    "instance".into(),
                    Value::Handle(RuntimeHandle::Owner(parent))
                )]
                .into()
            )
            .is_err()
        );
        let widget = host.widget_handle(a, f.label).unwrap();
        assert!(
            host.command(
                &scope,
                &call(&scope),
                HostOperation::UiClose,
                [(
                    "instance".into(),
                    Value::Handle(RuntimeHandle::Object(widget))
                )]
                .into()
            )
            .is_err()
        );
        let mut foreign = scope;
        foreign.owner.generation += 1;
        foreign.instance.owner = foreign.owner;
        assert!(
            host.query(
                &foreign,
                &call(&foreign),
                HostOperation::UiGetText,
                [(
                    "target".into(),
                    Value::Handle(RuntimeHandle::Object(widget))
                )]
                .into()
            )
            .is_err()
        );
        assert!(host.operation_spec(HostOperation::SceneLoad).is_none());
        assert_eq!(f.baseline(), before);
        run.stop(&mut host);
    });
}
#[test]
fn runtime_ui_host_close_invalidates_old_input_and_pending_delay_without_changing_author() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let doc = document(&f.session, f.asset);
        let behavior = doc
            .attachment
            .as_ref()
            .map(crate::run_compile::test_support::inline_owned)
            .unwrap();
        let handler = behavior.definition.handlers[0].clone();
        let graph = GraphTarget::Definition {
            definition: behavior.definition.id,
            graph: handler.graph,
        };
        let write = behavior
            .definition
            .graph(handler.graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| matches!(n.property, NodeProperty::HostCall(_)))
            .unwrap()
            .id;
        let delay = create_node(&mut f.session, &f.principal, f.asset, graph, T::Delay).await;
        connect(
            &mut f.session,
            &f.principal,
            f.asset,
            graph,
            (write, "then"),
            (delay, "exec"),
        )
        .await;
        execute(&mut f.session, &f.principal, ProjectCommand::SaveAll).await;
        f.prepared = frozen(&f.session, f.asset);
        let before = f.baseline();
        let mut host = f.host();
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let a = run.root_owner();
        let ia = run.root_instance().unwrap();
        host.driver_mut(a).unwrap().focus(f.button).unwrap();
        let lease = host.input_lease(a).unwrap();
        host.update_with_lease(
            run.session_mut(),
            Vec2::new(800., 600.),
            UiInput {
                activate: true,
                window_focused: Some(true),
                ..Default::default()
            },
            None,
            lease,
        )
        .unwrap();
        run.tick(Duration::from_millis(16), &mut host).unwrap();
        assert_eq!(run.session().observe_instance(ia).unwrap().waiting, 1);
        let scope = scope(a, ia);
        host.command(
            &scope,
            &call(&scope),
            HostOperation::UiClose,
            [("instance".into(), Value::Handle(RuntimeHandle::Owner(a)))].into(),
        )
        .unwrap();
        assert!(host.safe_point_required());
        assert_eq!(host.pump(run.session_mut()).closed, 1);
        assert!(
            host.update_with_lease(
                run.session_mut(),
                Vec2::new(800., 600.),
                UiInput {
                    activate: true,
                    ..Default::default()
                },
                None,
                lease
            )
            .is_err()
        );
        assert!(run.session().variable(ia, f.counter).is_err());
        run.tick(Duration::from_secs(2), &mut host).unwrap();
        assert_eq!(run.observe().waiting, 0);
        assert!(host.renderables().is_empty());
        assert_eq!(f.baseline(), before);
        run.stop(&mut host);
    });
}
#[test]
fn runtime_ui_host_password_handler_loads_but_protected_payload_never_reaches_blueprint() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let plan = UiAuthorCommandPlan::properties_set(
            Some(f.asset),
            vec![UiPropertyEdit {
                node: f.input,
                property: "attribute.password".into(),
                value: SemanticValue::Text("true".into()),
            }],
        )
        .unwrap();
        author(
            &mut f.session,
            &f.principal,
            f.asset,
            widget_ref(f.asset, plan.target),
            plan.operation,
            plan.arguments,
        )
        .await;
        author(
            &mut f.session,
            &f.principal,
            f.asset,
            blueprint_editor::behavior::behavior_owner_ref(f.asset.into_raw()),
            "behavior.event_handler_ensure",
            [
                (
                    name("behavior.host_event"),
                    SemanticValue::Text("ui.value_changed".into()),
                ),
                (
                    name("behavior.target"),
                    SemanticValue::Reference(Box::new(widget_ref(f.asset, f.input))),
                ),
            ]
            .into(),
        )
        .await;
        let behavior = document(&f.session, f.asset)
            .attachment
            .as_ref()
            .map(crate::run_compile::test_support::inline_owned)
            .unwrap();
        let handler = behavior
            .definition
            .handlers
            .iter()
            .find(|h| h.host_event == "ui.value_changed")
            .unwrap()
            .clone();
        let event = behavior
            .definition
            .events
            .iter()
            .find(|e| e.id == handler.event)
            .unwrap();
        assert_eq!(event.parameters.len(), 1);
        let parameter = event.parameters[0].id;
        let graph = GraphTarget::Definition {
            definition: behavior.definition.id,
            graph: handler.graph,
        };
        author(
            &mut f.session,
            &f.principal,
            f.asset,
            blueprint_editor::behavior::definition_ref(f.asset.into_raw(), behavior.definition.id),
            "behavior.variable_create",
            [
                (
                    name("behavior.name"),
                    SemanticValue::Text("captured".into()),
                ),
                (name("behavior.type"), SemanticValue::Text("string".into())),
            ]
            .into(),
        )
        .await;
        let variable = document(&f.session, f.asset)
            .attachment
            .as_ref()
            .map(crate::run_compile::test_support::inline_owned)
            .unwrap()
            .definition
            .variables
            .iter()
            .find(|v| v.name == "captured")
            .unwrap()
            .id;
        let read = create_node(
            &mut f.session,
            &f.principal,
            f.asset,
            graph,
            T::EventParameter,
        )
        .await;
        let set = create_node(&mut f.session, &f.principal, f.asset, graph, T::SetVariable).await;
        property(
            &mut f.session,
            &f.principal,
            f.asset,
            graph,
            read,
            "blueprint.symbol",
            SemanticValue::Reference(Box::new(SemanticRef::document_path(
                name("blueprint.interface_port"),
                f.asset.into_raw(),
                SemanticPath::new(format!(
                    "behavior/{}/events/{}/ports/{parameter}",
                    behavior.definition.id, handler.event
                ))
                .unwrap(),
            ))),
        )
        .await;
        property(
            &mut f.session,
            &f.principal,
            f.asset,
            graph,
            set,
            "blueprint.symbol",
            SemanticValue::Reference(Box::new(blueprint_editor::behavior::member_ref(
                f.asset.into_raw(),
                behavior.definition.id,
                "variables",
                variable,
            ))),
        )
        .await;
        connect(
            &mut f.session,
            &f.principal,
            f.asset,
            graph,
            (handler.entry, "then"),
            (set, "exec"),
        )
        .await;
        connect(
            &mut f.session,
            &f.principal,
            f.asset,
            graph,
            (read, "out"),
            (set, "value"),
        )
        .await;
        execute(&mut f.session, &f.principal, ProjectCommand::SaveAll).await;
        f.prepared = frozen(&f.session, f.asset);
        let before = f.baseline();
        let mut host = f.host();
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let owner = run.root_owner();
        let instance = run.root_instance().unwrap();
        host.driver_mut(owner).unwrap().focus(f.input).unwrap();
        let lease = host.input_lease(owner).unwrap();
        let frame = host
            .update_with_lease(
                run.session_mut(),
                Vec2::new(800., 600.),
                UiInput {
                    text_edit: Some(eui::TextEditState {
                        insert: Some("synthetic-not-a-credential".into()),
                        ..Default::default()
                    }),
                    window_focused: Some(true),
                    ..Default::default()
                },
                None,
                lease,
            )
            .unwrap();
        assert!(
            frame
                .events
                .iter()
                .any(|e| e.sensitive && e.value.is_none())
        );
        assert!(frame.frame.actions.is_empty());
        assert!(frame.frame.ui_events.is_empty());
        run.tick(Duration::from_millis(16), &mut host).unwrap();
        assert_eq!(
            run.session().variable(instance, variable).unwrap(),
            Value::Str(String::new())
        );
        assert!(host.driver(owner).unwrap().get_text(f.input).is_err());
        assert!(
            host.diagnostics()
                .any(|e| *e == RuntimeUiHostError::SensitiveValueUnsupported)
        );
        assert!(
            host.logs()
                .all(|line| !line.contains("synthetic-not-a-credential"))
        );
        assert_eq!(f.baseline(), before);
        run.stop(&mut host);
    });
}
#[test]
fn runtime_ui_host_initial_overrides_are_independent_and_invalid_override_retires_candidate() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.baseline();
        let mut host = f.host();
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let parent = run.application_owner();
        let ia = run.root_instance().unwrap();
        let resource = frozen_reference(&f.prepared.frozen, f.asset, None).unwrap();
        let b = host
            .prepare_instance(
                run.session_mut(),
                parent,
                resource,
                [(f.counter, Value::Float(10.))].into(),
            )
            .unwrap();
        host.mount_prepared(run.session_mut(), b, "right").unwrap();
        let ib = host.behavior_instance(b).unwrap().unwrap();
        assert_eq!(
            run.session().variable(ib, f.counter).unwrap(),
            Value::Float(10.)
        );
        assert_eq!(
            run.session().variable(ia, f.counter).unwrap(),
            Value::Float(0.)
        );
        let owners = run.observe().owners;
        assert!(
            host.prepare_instance(
                run.session_mut(),
                parent,
                resource,
                [(f.counter, Value::Str("bad".into()))].into()
            )
            .is_err()
        );
        assert_eq!(run.observe().owners, owners);
        assert_eq!(host.renderables().len(), 2);
        assert_eq!(f.baseline(), before);
        run.stop(&mut host);
    });
}
#[test]
fn runtime_ui_host_create_task_prepares_before_mount_then_safe_point_runs_lifecycle_once() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let behavior = document(&f.session, f.asset)
            .attachment
            .as_ref()
            .map(crate::run_compile::test_support::inline_owned)
            .unwrap();
        let definition = behavior.definition.id;
        let handler = behavior.definition.handlers[0].clone();
        let graph = GraphTarget::Definition {
            definition,
            graph: handler.graph,
        };
        let write = behavior
            .definition
            .graph(handler.graph)
            .unwrap()
            .nodes
            .iter()
            .find(|n| matches!(n.property, NodeProperty::HostCall(_)))
            .unwrap()
            .id;
        let root = blueprint_editor::behavior::definition_ref(f.asset.into_raw(), definition);
        author(
            &mut f.session,
            &f.principal,
            f.asset,
            root.clone(),
            "behavior.variable_create",
            [
                (name("behavior.name"), SemanticValue::Text("created".into())),
                (name("behavior.type"), SemanticValue::Text("handle".into())),
            ]
            .into(),
        )
        .await;
        let variable = document(&f.session, f.asset)
            .attachment
            .as_ref()
            .map(crate::run_compile::test_support::inline_owned)
            .unwrap()
            .definition
            .variables
            .iter()
            .find(|v| v.name == "created")
            .unwrap()
            .id;
        author(
            &mut f.session,
            &f.principal,
            f.asset,
            root,
            "behavior.binding_create",
            [
                (
                    name("behavior.name"),
                    SemanticValue::Text("self_resource".into()),
                ),
                (
                    name("behavior.kind"),
                    SemanticValue::Text("resource".into()),
                ),
            ]
            .into(),
        )
        .await;
        let binding = document(&f.session, f.asset)
            .attachment
            .as_ref()
            .map(crate::run_compile::test_support::inline_owned)
            .unwrap()
            .definition
            .bindings
            .iter()
            .find(|v| v.name == "self_resource")
            .unwrap()
            .id;
        let binding_ref = blueprint_editor::behavior::member_ref(
            f.asset.into_raw(),
            definition,
            "bindings",
            binding,
        );
        author(
            &mut f.session,
            &f.principal,
            f.asset,
            binding_ref.clone(),
            "behavior.resource_bind",
            [(
                name("behavior.resource"),
                SemanticValue::Object(
                    [
                        (
                            name("behavior.asset"),
                            SemanticValue::Text(f.asset.to_string()),
                        ),
                        (
                            name("behavior.expected_kind"),
                            SemanticValue::Text("ui".into()),
                        ),
                    ]
                    .into(),
                ),
            )]
            .into(),
        )
        .await;
        let get = create_node(&mut f.session, &f.principal, f.asset, graph, T::GetBinding).await;
        let create = create_node(&mut f.session, &f.principal, f.asset, graph, T::HostTask).await;
        let capture =
            create_node(&mut f.session, &f.principal, f.asset, graph, T::SetVariable).await;
        let mount = create_node(&mut f.session, &f.principal, f.asset, graph, T::HostCommand).await;
        let region = create_node(&mut f.session, &f.principal, f.asset, graph, T::Name).await;
        property(
            &mut f.session,
            &f.principal,
            f.asset,
            graph,
            get,
            "blueprint.symbol",
            SemanticValue::Reference(Box::new(binding_ref)),
        )
        .await;
        property(
            &mut f.session,
            &f.principal,
            f.asset,
            graph,
            capture,
            "blueprint.symbol",
            SemanticValue::Reference(Box::new(blueprint_editor::behavior::member_ref(
                f.asset.into_raw(),
                definition,
                "variables",
                variable,
            ))),
        )
        .await;
        for (node, operation) in [(create, "ui.create"), (mount, "ui.mount")] {
            property(
                &mut f.session,
                &f.principal,
                f.asset,
                graph,
                node,
                "blueprint.host_signature",
                SemanticValue::Object(
                    [
                        (
                            name("blueprint.host_operation"),
                            SemanticValue::Text(operation.into()),
                        ),
                        (name("blueprint.host_version"), SemanticValue::Integer(1)),
                    ]
                    .into(),
                ),
            )
            .await;
        }
        property(
            &mut f.session,
            &f.principal,
            f.asset,
            graph,
            region,
            "blueprint.value",
            SemanticValue::Text("right".into()),
        )
        .await;
        for (a, out, b, input) in [
            (write, "then", create, "exec"),
            (get, "out", create, "resource"),
            (create, "completed", capture, "exec"),
            (create, "instance", capture, "value"),
            (capture, "then", mount, "exec"),
            (capture, "out", mount, "instance"),
            (region, "value", mount, "region"),
        ] {
            connect(
                &mut f.session,
                &f.principal,
                f.asset,
                graph,
                (a, out),
                (b, input),
            )
            .await;
        }
        execute(&mut f.session, &f.principal, ProjectCommand::SaveAll).await;
        f.prepared = frozen(&f.session, f.asset);
        let before = f.baseline();
        let mut host = f.host();
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let a = run.root_owner();
        let ia = run.root_instance().unwrap();
        host.driver_mut(a).unwrap().focus(f.button).unwrap();
        let lease = host.input_lease(a).unwrap();
        host.update_with_lease(
            run.session_mut(),
            Vec2::new(800., 600.),
            UiInput {
                activate: true,
                window_focused: Some(true),
                ..Default::default()
            },
            None,
            lease,
        )
        .unwrap();
        run.tick(Duration::from_millis(16), &mut host).unwrap();
        assert_eq!(host.pending_len(), 1);
        assert_eq!(host.renderables().len(), 1);
        assert_eq!(run.session().variable(ia, variable).unwrap(), Value::None);
        run.pause().unwrap();
        assert_eq!(host.pump(run.session_mut()).created, 0);
        assert_eq!(host.pending_len(), 1);
        run.resume().unwrap();
        assert_eq!(host.pump(run.session_mut()).created, 1);
        assert_eq!(host.renderables().len(), 1);
        run.tick(Duration::from_millis(16), &mut host).unwrap();
        assert!(host.safe_point_required());
        let Value::Handle(RuntimeHandle::Owner(b)) = run.session().variable(ia, variable).unwrap()
        else {
            panic!("UiCreate did not deliver a typed Owner");
        };
        assert!(host.owner_region(b).unwrap().is_none());
        assert_eq!(host.pump(run.session_mut()).mounted, 1);
        assert!(!host.safe_point_required());
        assert_eq!(host.renderables().len(), 2);
        assert!(
            host.owner_region(b)
                .unwrap()
                .as_ref()
                .is_some_and(|(region, _)| region == "right")
        );
        run.tick(Duration::from_millis(16), &mut host).unwrap();
        assert_eq!(
            run.session()
                .variable(host.behavior_instance(b).unwrap().unwrap(), f.counter)
                .unwrap(),
            Value::Float(0.)
        );
        assert_eq!(f.baseline(), before);
        run.stop(&mut host);
    });
}
#[test]
fn runtime_ui_host_current_static_ui_materializes_without_author_change() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(22_000_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "current static UI");
        let scope = "project"
            .parse::<cell_permission::ScopePath>()
            .unwrap()
            .child(project.to_string())
            .unwrap();
        for capability in [
            "asset.view",
            "project.checkpoint",
            "project.resource.create",
            "project.domain.edit",
            "project.domain.commit",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            ProjectResourceState::new(catalog, Default::default()).unwrap(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(23_000_000),
            Default::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
            .unwrap();

        execute(
            &mut session,
            &principal,
            ProjectCommand::CreateAsset {
                parent: ProjectEntryRef::Project { id: project },
                name: "Static.eui".into(),
                kind: AssetKind::Custom("ui".into()),
            },
        )
        .await;
        let asset = *session.state().catalog.assets.keys().next().unwrap();
        let root = UiProjectAdapter::initial_root(asset);
        author(
            &mut session,
            &principal,
            asset,
            widget_ref(asset, root),
            "ui.widget_create",
            [(name("ui.widget_kind"), SemanticValue::Text("label".into()))].into(),
        )
        .await;
        let adapter = UiProjectAdapter::new();
        let doc = adapter
            .decode_layout(&session.state().working_copies[&asset].bytes)
            .unwrap();
        let label = doc.nodes[&root].children[0].child;
        for (field, value) in [("text", SemanticValue::Text("current static".into()))] {
            author(
                &mut session,
                &principal,
                asset,
                widget_ref(asset, label),
                "ui.property_set",
                [
                    (name("ui.property_name"), SemanticValue::Text(field.into())),
                    (name("ui.property_value"), value),
                ]
                .into(),
            )
            .await;
        }
        execute(&mut session, &principal, ProjectCommand::SaveAll).await;
        let before = (
            session.revision(),
            session.state().clone(),
            session.history_state(),
        );
        let input = frozen(&session, asset);
        assert!(input.programs.is_empty());
        let mut host = RuntimeUiHost::new(
            input.clone(),
            WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            Theme::default(),
        );
        host.set_region_size("main", Vec2::new(800., 600.)).unwrap();
        let mut run = ApplicationRun::start(input, &mut host).unwrap();
        let owner = run.root_owner();
        assert!(run.root_instance().is_none());
        assert_eq!(
            host.driver(owner).unwrap().get_text(label).unwrap(),
            "current static"
        );
        let frame = host.arrange(owner, Vec2::new(800., 600.)).unwrap();
        assert!(frame.events.is_empty());
        assert_eq!(
            (
                session.revision(),
                session.state().clone(),
                session.history_state()
            ),
            before
        );
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(
                &session.state().working_copies[&asset].bytes
            )
            .unwrap()["schema_version"],
            ui_editor::layout_document::LAYOUT_DOCUMENT_SCHEMA_VERSION
        );
        run.stop(&mut host);
    });
}
#[test]
fn runtime_ui_host_paused_close_delivers_one_unmount_and_clears_owner_now() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        author(
            &mut f.session,
            &f.principal,
            f.asset,
            blueprint_editor::behavior::behavior_owner_ref(f.asset.into_raw()),
            "behavior.event_handler_ensure",
            [(
                name("behavior.host_event"),
                SemanticValue::Text("ui.unmount".into()),
            )]
            .into(),
        )
        .await;
        let behavior = document(&f.session, f.asset)
            .attachment
            .as_ref()
            .map(crate::run_compile::test_support::inline_owned)
            .unwrap();
        let handler = behavior
            .definition
            .handlers
            .iter()
            .find(|h| h.host_event == "ui.unmount")
            .unwrap()
            .clone();
        let graph = GraphTarget::Definition {
            definition: behavior.definition.id,
            graph: handler.graph,
        };
        let message = create_node(&mut f.session, &f.principal, f.asset, graph, T::String).await;
        let log = create_node(&mut f.session, &f.principal, f.asset, graph, T::HostCommand).await;
        property(
            &mut f.session,
            &f.principal,
            f.asset,
            graph,
            message,
            "blueprint.value",
            SemanticValue::Text("unmount-once".into()),
        )
        .await;
        property(
            &mut f.session,
            &f.principal,
            f.asset,
            graph,
            log,
            "blueprint.host_signature",
            SemanticValue::Object(
                [
                    (
                        name("blueprint.host_operation"),
                        SemanticValue::Text("runtime.log".into()),
                    ),
                    (name("blueprint.host_version"), SemanticValue::Integer(1)),
                ]
                .into(),
            ),
        )
        .await;
        connect(
            &mut f.session,
            &f.principal,
            f.asset,
            graph,
            (handler.entry, "then"),
            (log, "exec"),
        )
        .await;
        connect(
            &mut f.session,
            &f.principal,
            f.asset,
            graph,
            (message, "value"),
            (log, "value"),
        )
        .await;
        execute(&mut f.session, &f.principal, ProjectCommand::SaveAll).await;
        f.prepared = frozen(&f.session, f.asset);
        let before = f.baseline();
        let mut host = f.host();
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let owner = run.root_owner();
        let instance = run.root_instance().unwrap();
        let scope = scope(owner, instance);
        host.command(
            &scope,
            &call(&scope),
            HostOperation::UiClose,
            [(
                "instance".into(),
                Value::Handle(RuntimeHandle::Owner(owner)),
            )]
            .into(),
        )
        .unwrap();
        run.pause().unwrap();
        assert_eq!(host.pump(run.session_mut()).closed, 1);
        assert_eq!(host.logs().filter(|s| *s == "unmount-once").count(), 1);
        assert!(host.renderables().is_empty());
        assert_eq!(host.pending_len(), 0);
        run.stop(&mut host);
        assert_eq!(host.logs().filter(|s| *s == "unmount-once").count(), 1);
        assert_eq!(f.baseline(), before);
    });
}
#[test]
fn runtime_ui_host_focus_intents_are_owned_coalesced_and_retire_on_layout_theme_close() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.baseline();
        let mut host = f.host();
        let mut run = ApplicationRun::start(f.prepared.clone(), &mut host).unwrap();
        let owner = run.root_owner();
        let instance = run.root_instance().unwrap();
        let scope = scope(owner, instance);
        let target = Value::Handle(RuntimeHandle::Object(
            host.widget_handle(owner, f.input).unwrap(),
        ));
        let focus = |host: &mut RuntimeUiHost| {
            host.command(
                &scope,
                &call(&scope),
                HostOperation::UiFocus,
                [("target".into(), target.clone())].into(),
            )
            .unwrap()
        };
        focus(&mut host);
        focus(&mut host);
        let intents = host.take_focus_intents();
        assert_eq!(intents.len(), 1);
        assert_eq!(intents[0], host.input_lease(owner).unwrap());
        assert_eq!(intents[0].owner.run, run.session().run_id());
        assert!(host.take_focus_intents().is_empty());
        let old = intents[0];
        host.set_region_size("main", Vec2::new(900., 600.)).unwrap();
        assert_ne!(old, host.input_lease(owner).unwrap());
        focus(&mut host);
        let old = host.take_focus_intents()[0];
        let theme = Theme {
            mode: eui::ThemeMode::Light,
            ..Default::default()
        };
        host.set_theme(theme).unwrap();
        assert_ne!(old, host.input_lease(owner).unwrap());
        host.driver_mut(owner)
            .unwrap()
            .set_host_focus(true)
            .unwrap();
        focus(&mut host);
        run.session_mut().close_owner(owner, &mut host).unwrap();
        assert!(host.take_focus_intents().is_empty());
        assert!(host.input_lease(owner).is_err());
        assert_eq!(f.baseline(), before);
        run.stop(&mut host);
    });
}

#[path = "automation_tests.rs"]
mod automation_tests;

#[test]
fn canonical_input_frame_keeps_ime_commit_order_and_does_not_change_author_state() {
    pollster::block_on(async {
        let fixture = Fixture::new().await;
        let before = fixture.baseline();
        let mut host = fixture.host();
        let mut run = ApplicationRun::start(fixture.prepared.clone(), &mut host).unwrap();
        let owner = run.root_owner();
        host.arrange(owner, Vec2::new(800., 600.)).unwrap();
        host.focus_composed_root(owner).unwrap();
        host.driver_mut(owner)
            .unwrap()
            .focus(fixture.input)
            .unwrap();
        let mut collector = input::UiInputCollector::default();
        collector.focus_gained();
        collector.command(input::UiInputCommand::SelectAll);
        collector.preedit_text("拼音", Some((0, 6)));
        collector.preedit_text("", None);
        collector.insert_text("中文");
        let input = collector.next_frame_with_delta(None, 0.125);
        let frame = host
            .update_input_frame(run.session_mut(), owner, Vec2::new(800., 600.), &input)
            .unwrap();
        assert_eq!(
            host.driver(owner).unwrap().get_text(fixture.input).unwrap(),
            "中文"
        );
        assert_eq!(
            frame
                .events
                .iter()
                .filter(|event| event.source == fixture.input
                    && event.kind == RuntimeUiEventKind::ValueChanged)
                .count(),
            1
        );
        collector.command(input::UiInputCommand::SelectAll);
        collector.insert_text("下一帧");
        host.update_input_frame(
            run.session_mut(),
            owner,
            Vec2::new(800., 600.),
            &collector.next_frame_with_delta(None, 0.0),
        )
        .unwrap();
        assert_eq!(
            host.driver(owner).unwrap().get_text(fixture.input).unwrap(),
            "下一帧"
        );
        assert_eq!(fixture.baseline(), before);
    });
}

#[test]
fn canonical_regions_translate_pointer_and_route_text_and_clipboard_to_focused_owner() {
    pollster::block_on(async {
        use ui_editor::layout_document::{StoredAlign, StoredItemLayout, StoredLength, StoredSlot};

        let mut fixture = Fixture::new().await;
        // The shared fixture starts with overlapping Overlay slots. Give this
        // real-pointer test distinct authored targets before freezing its input.
        let plan = UiAuthorCommandPlan::layout_set(
            Some(fixture.asset),
            [fixture.button, fixture.label, fixture.input]
                .into_iter()
                .enumerate()
                .map(|(index, node)| {
                    (
                        node,
                        StoredSlot::Overlay {
                            item: StoredItemLayout {
                                width: StoredLength::Pixels(240.),
                                height: StoredLength::Pixels(48.),
                                margin: [16., 16. + index as f32 * 80., 0., 0.],
                                ..Default::default()
                            },
                            horizontal: StoredAlign::Start,
                            vertical: StoredAlign::Start,
                        },
                    )
                })
                .collect(),
        )
        .unwrap();
        author(
            &mut fixture.session,
            &fixture.principal,
            fixture.asset,
            widget_ref(fixture.asset, plan.target),
            plan.operation,
            plan.arguments,
        )
        .await;
        fixture.prepared = frozen(&fixture.session, fixture.asset);
        let before = fixture.baseline();
        let mut host = fixture.host();
        let mut run = ApplicationRun::start(fixture.prepared.clone(), &mut host).unwrap();
        let a = run.root_owner();
        let resource = frozen_reference(&fixture.prepared.frozen, fixture.asset, None).unwrap();
        let app = run.application_owner();
        let b = host
            .prepare_instance(run.session_mut(), app, resource, Default::default())
            .unwrap();
        host.mount_prepared(run.session_mut(), b, "right").unwrap();
        for owner in [a, b] {
            host.arrange(owner, Vec2::new(800., 600.)).unwrap();
        }
        let bounds_a = math::Rect::from_min_max(Vec2::ZERO, Vec2::new(800., 600.));
        let bounds_b = math::Rect::from_min_max(Vec2::new(1000., 0.), Vec2::new(1800., 600.));
        let widget = host.driver(b).unwrap().widget_for(fixture.button).unwrap();
        let center = host
            .scene(b)
            .unwrap()
            .with_widget(widget, |widget| {
                (widget.bounds().min + widget.bounds().max) * 0.5
            })
            .unwrap()
            + bounds_b.min;
        assert_eq!(
            host.scene(b)
                .unwrap()
                .hit_test_widget(center - bounds_b.min),
            Some(widget),
            "the canonical pointer fixture must target the visible button; button={:?}, label={:?}, input={:?}",
            host.scene(b)
                .unwrap()
                .with_widget(widget, |widget| widget.bounds()),
            host.scene(b).unwrap().with_widget(
                host.driver(b).unwrap().widget_for(fixture.label).unwrap(),
                |widget| widget.bounds()
            ),
            host.scene(b).unwrap().with_widget(
                host.driver(b).unwrap().widget_for(fixture.input).unwrap(),
                |widget| widget.bounds()
            ),
        );
        let mut collector = input::UiInputCollector::default();
        collector.focus_gained();
        collector.pointer_moved(center);
        collector.primary_pressed();
        collector.primary_released();
        let input = collector.next_frame_with_delta(None, 0.0);
        let ignored = host
            .update_input_frame_in_region(run.session_mut(), a, bounds_a, &input, false)
            .unwrap();
        let clicked = host
            .update_input_frame_in_region(run.session_mut(), b, bounds_b, &input, true)
            .unwrap();
        assert!(
            ignored
                .events
                .iter()
                .all(|e| e.kind != RuntimeUiEventKind::Activated)
        );
        assert_eq!(
            clicked
                .events
                .iter()
                .filter(|e| e.source == fixture.button && e.kind == RuntimeUiEventKind::Activated)
                .count(),
            1
        );
        host.driver_mut(b).unwrap().focus(fixture.input).unwrap();
        collector.command(input::UiInputCommand::SelectAll);
        collector.insert_text("区域B");
        let input = collector.next_frame_with_delta(None, 0.0);
        host.update_input_frame_in_region(run.session_mut(), a, bounds_a, &input, false)
            .unwrap();
        host.update_input_frame_in_region(run.session_mut(), b, bounds_b, &input, true)
            .unwrap();
        assert_eq!(
            host.driver(b).unwrap().get_text(fixture.input).unwrap(),
            "区域B"
        );
        assert_ne!(
            host.driver(a).unwrap().get_text(fixture.input).unwrap(),
            "区域B"
        );
        assert_eq!(
            host.clipboard_context().unwrap().1.widget,
            host.driver(b).unwrap().widget_for(fixture.input).unwrap()
        );
        collector.command(input::UiInputCommand::Paste);
        let frame = host
            .update_input_frame_in_region(
                run.session_mut(),
                b,
                bounds_b,
                &collector.next_frame_with_delta(None, 0.0),
                true,
            )
            .unwrap();
        let request = frame
            .frame
            .clipboard_requests
            .iter()
            .find(|request| request.operation == eui::ClipboardOperation::Paste)
            .unwrap();
        assert!(
            host.complete_clipboard(request.completion(Ok(Some("过期剪贴板".into()))))
                .unwrap()
        );
        collector.pointer_moved(center);
        collector.focus_lost();
        host.update_input_frame_in_region(
            run.session_mut(),
            b,
            bounds_b,
            &collector.next_frame_with_delta(None, 0.0),
            true,
        )
        .unwrap();
        assert_eq!(
            host.driver(b).unwrap().get_text(fixture.input).unwrap(),
            "区域B"
        );
        assert!(host.clipboard_context().is_none());
        host.update_input_frame_in_region(
            run.session_mut(),
            b,
            bounds_b,
            &collector.next_frame_with_delta(None, 0.0),
            true,
        )
        .unwrap();
        assert!(
            host.clipboard_context().is_none(),
            "an idle frame cannot restore OS window focus"
        );
        assert_eq!(fixture.baseline(), before);
        run.stop(&mut host);
    });
}
