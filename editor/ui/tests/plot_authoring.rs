use blueprint_definition::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use cell_ui::{UiLayoutNode, plot::*};
use std::collections::BTreeMap;
fn fixture() -> (
    BlueprintDefinition,
    PlotCurveBinding,
    BTreeMap<cell_ui::UiNodeId, UiLayoutNode<cell_project::ProjectDomainAssetReference>>,
) {
    let mut ids = SystemIdGenerator;
    let mut d = BlueprintDefinition::new(ids.generate());
    let graph = ids.generate();
    let function = ids.generate();
    let x = ids.generate();
    let a = ids.generate();
    let y = ids.generate();
    let variable = ids.generate();
    let node = UiLayoutNode::new("Plot");
    d.variables.push(VariableDeclaration {
        id: variable,
        name: "a".into(),
        data_type: PinType::Number,
        default: AuthorValue::Number(1.),
    });
    d.interfaces.push(InterfaceDeclaration {
        id: function,
        name: "f(x,a)".into(),
        kind: InterfaceKind::Function,
        purity: FunctionPurity::Pure,
        visibility: InterfaceVisibility::Private,
        inputs: vec![
            PortDeclaration {
                id: x,
                name: "x".into(),
                data_type: PinType::Number,
            },
            PortDeclaration {
                id: a,
                name: "a".into(),
                data_type: PinType::Number,
            },
        ],
        outputs: vec![PortDeclaration {
            id: y,
            name: "y".into(),
            data_type: PinType::Number,
        }],
        graph: Some(graph),
        variable: None,
        event: None,
    });
    let mut entry = NodeData::new(ids.generate(), NodeTemplate::FunctionEntry);
    entry.property = NodeProperty::Export(Some(function));
    let mut ret = NodeData::new(ids.generate(), NodeTemplate::Return);
    ret.property = NodeProperty::Export(Some(function));
    d.graphs.push(GraphDefinition {
        id: graph,
        name: "f".into(),
        locals: vec![],
        data: GraphData {
            nodes: vec![entry, ret],
            connections: vec![],
            presentation: Default::default(),
        },
    });
    for i in 0..2 {
        let mut n = d.graphs[0].data.nodes[i].clone();
        n.dynamic_pins = node_signature(&d, graph, &n, &[]).unwrap();
        let ns = NamespacedIdGenerator::new(*n.id.as_raw());
        n.pins = n
            .dynamic_pins
            .iter()
            .map(|p| ns.derive(format!("pin/{}", p.id)))
            .collect();
        d.graphs[0].data.nodes[i] = n;
    }
    let e = &d.graphs[0].data.nodes[0];
    let r = &d.graphs[0].data.nodes[1];
    d.graphs[0].data.connections = vec![
        ConnectionData {
            from_node: e.id,
            from_pin: e.pins[0],
            to_node: r.id,
            to_pin: r.pins[0],
        },
        ConnectionData {
            from_node: e.id,
            from_pin: e.pins[1],
            to_node: r.id,
            to_pin: r.pins[1],
        },
    ];
    d.validate(Default::default()).unwrap();
    let c = PlotCurveBinding {
        version: PLOT_BINDING_VERSION,
        id: ids.generate(),
        target: node.id,
        behavior_slot: ids.generate(),
        definition: d.id,
        function,
        x,
        y,
        valid: None,
        parameters: BTreeMap::from([(a, variable)]),
        label: "曲线".into(),
        color: [0.2, 0.4, 0.8, 1.],
        domain: Some([-2., 2.]),
    };
    (d, c, BTreeMap::from([(node.id, node)]))
}

fn document() -> ui_editor::layout_document::LayoutDocument {
    let (definition, curve, nodes) = fixture();
    let root = nodes[&curve.target].clone();
    let mut doc = ui_editor::layout_document::LayoutDocument::new("Plot QA", root);
    doc.attachment = Some(BehaviorAttachment::from_inline(
        curve.behavior_slot,
        EmbeddedBehavior {
            definition,
            slot: Default::default(),
        },
    ));
    doc.plot_curves.push(curve);
    doc
}
#[test]
fn plot_author_codec_retains_binding_and_rejects_stale_slot_or_missing_parameter() {
    let adapter = ui_editor::UiProjectAdapter::new();
    let doc = document();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let reopened = adapter.decode_layout(&bytes).unwrap();
    assert_eq!(reopened, doc);
    assert_eq!(adapter.encode_layout(&reopened).unwrap(), bytes);
    let mut stale = doc.clone();
    stale.plot_curves[0].behavior_slot = SystemIdGenerator.generate();
    assert!(adapter.encode_layout(&stale).is_err());
    let mut incomplete = doc.clone();
    incomplete.plot_curves[0].parameters.clear();
    assert!(adapter.encode_layout(&incomplete).is_err());
    assert_eq!(doc.plot_curves.len(), 1);
}
#[test]
fn plot_draft_is_disposable_and_finish_has_no_author_mutation() {
    use ui_editor::plot_authoring::PlotBindingDraft;
    let doc = document();
    let before = doc.clone();
    let curve = &doc.plot_curves[0];
    let definition = doc
        .attachment
        .as_ref()
        .unwrap()
        .source
        .inline_definition()
        .unwrap();
    let mut draft = PlotBindingDraft {
        target: curve.target,
        function: curve.function,
        x: curve.x,
        y: curve.y,
        valid: curve.valid,
        parameters: BTreeMap::new(),
    };
    assert!(draft.finish(&doc, definition).is_err());
    draft.parameters = curve.parameters.clone();
    let completed = draft.finish(&doc, definition).unwrap();
    assert_ne!(completed.id, curve.id);
    assert_eq!(completed.parameters, curve.parameters);
    drop(draft);
    assert_eq!(doc, before);
}

mod session_commands {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;
    #[allow(unused_imports)]
    use ui_editor::layout_document::IntoStoredSlot;

    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    use cell_permission::{
        Effect, PolicyId, PolicyRule, PrincipalContext, ScopePath, SubjectSelector,
    };
    use cell_project::{
        ProjectAccessMode, ProjectCommand, ProjectCommandId, ProjectCommandRequest,
        ProjectCommandStatus, ProjectResourceSession, ProjectResourceState,
    };
    use cell_semantics::{
        SemanticActionRequest, SemanticName, SemanticPath, SemanticRef, SemanticRequestId,
        SemanticValue,
    };
    use cell_storage::MemoryStorage;
    use db::{AssetKind, AssetPath, AssetRecord, ProjectId, ResourceCatalog};
    use ui_editor::UiProjectAdapter;

    struct Fixture {
        principal: PrincipalContext,
        ids: SequenceIdGenerator,
        asset: db::AssetId,
        session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    }

    impl Fixture {
        async fn new() -> Self {
            Self::with_adapter(UiProjectAdapter::new()).await
        }
        async fn with_adapter(adapter: UiProjectAdapter) -> Self {
            let mut ids = SequenceIdGenerator::new(1_000);
            let project = ids.generate::<ProjectId>();
            let asset = ids.generate();
            let principal = PrincipalContext::new(ids.generate());
            let mut catalog = ResourceCatalog::new(project, "UI Domain");
            let now = chrono::Utc::now();
            catalog.assets.insert(
                asset,
                AssetRecord {
                    id: asset,
                    kind: AssetKind::Custom("ui".into()),
                    path: AssetPath::new("UI/Main.eui").unwrap(),
                    display_name: "Main".into(),
                    tags: BTreeSet::new(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
            let scope = "project"
                .parse::<ScopePath>()
                .unwrap()
                .child(project.to_string())
                .unwrap();
            for capability in [
                "asset.view",
                "project.checkpoint",
                "project.resource.create",
                "project.resource.duplicate",
                "project.resource.delete",
                "project.resource.restore",
                "project.domain.edit",
                "project.domain.commit",
                "project.resource.rename",
            ] {
                catalog
                    .policies
                    .insert(PolicyRule::new(
                        ids.generate::<PolicyId>(),
                        SubjectSelector::Principal(principal.principal()),
                        capability.parse().unwrap(),
                        scope.clone(),
                        Effect::Allow,
                    ))
                    .unwrap();
            }
            let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
            let mut session = ProjectResourceSession::create(
                MemoryStorage::default(),
                state,
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(10_000),
                Default::default(),
            )
            .await
            .unwrap();
            session.register_domain_adapter(Arc::new(adapter)).unwrap();
            Self {
                principal,
                ids: SequenceIdGenerator::new(20_000),
                asset,
                session,
            }
        }

        fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
            ProjectCommandRequest {
                command_id: self.ids.generate::<ProjectCommandId>(),
                expected_revision: self.session.revision(),
                principal: self.principal.clone(),
                label: "测试项目命令".into(),
                merge_key: None,
                dry_run: false,
                command,
            }
        }

        async fn execute(&mut self, command: ProjectCommand) {
            let request = self.request(command);
            let result = self.session.execute(&request).await;
            assert_eq!(
                result.status,
                ProjectCommandStatus::Applied,
                "{:?}",
                result.diagnostics
            );
        }

        fn action(
            &mut self,
            target: ui_editor::NodeId,
            operation: &str,
            arguments: BTreeMap<SemanticName, SemanticValue>,
            revision: u64,
        ) -> ProjectCommand {
            ProjectCommand::ApplySemanticAction {
                asset: self.asset,
                request: SemanticActionRequest {
                    request_id: self.ids.generate::<SemanticRequestId>(),
                    target: widget_ref(self.asset, target),
                    operation: name(operation),
                    arguments,
                    expected_revision: Some(revision),
                    dry_run: false,
                },
            }
        }
    }

    fn widget_ref(asset: db::AssetId, node: ui_editor::NodeId) -> SemanticRef {
        SemanticRef::document_path(
            name("ui.widget"),
            asset.into_raw(),
            SemanticPath::new(format!("ui/widget/{node}")).unwrap(),
        )
    }

    fn name(value: &str) -> SemanticName {
        SemanticName::new(value).unwrap()
    }

    #[test]
    fn plot_binding_commands_are_atomic_undoable_and_survive_save_reopen() {
        pollster::block_on(async {
            let mut f = Fixture::new().await;
            let adapter = UiProjectAdapter::new();
            let mut doc = super::document();
            let curve = doc.plot_curves.remove(0);
            f.execute(ProjectCommand::ReplaceAssetContent {
                asset: f.asset,
                role: "content".into(),
                bytes: adapter.encode_layout(&doc).unwrap(),
            })
            .await;
            let before = f.session.state().working_copies[&f.asset].bytes.clone();
            let history = f.session.history_state().undo_len;
            let revision = f.session.state().working_copies[&f.asset].revision;
            let command = f.action(
                curve.target,
                "ui.plot_curve_set",
                BTreeMap::from([(
                    name("ui.curve"),
                    UiProjectAdapter::plot_curve_value(&curve).unwrap(),
                )]),
                revision,
            );
            let stale = f.request(command.clone());
            let request = f.request(command);
            let applied = f.session.execute(&request).await;
            assert_eq!(applied.status, ProjectCommandStatus::Applied);
            assert!(applied.diff.changes.iter().any(|change| matches!(change,
                cell_project::ProjectChange::Semantic { diff, .. } if diff.changes.iter().any(|change| matches!(change,
                    cell_semantics::SemanticChange::PropertyChanged { property, before, after, .. }
                    if property.as_str() == "ui.plot_curves" && before != after)))));
            assert_eq!(f.session.history_state().undo_len, history + 1);
            let accepted = f.session.state().working_copies[&f.asset].bytes.clone();
            assert_eq!(
                adapter.decode_layout(&accepted).unwrap().plot_curves,
                vec![curve.clone()]
            );
            assert_eq!(
                f.session.execute(&stale).await.status,
                ProjectCommandStatus::Conflict
            );
            assert_eq!(f.session.state().working_copies[&f.asset].bytes, accepted);
            f.execute(ProjectCommand::Undo).await;
            assert_eq!(f.session.state().working_copies[&f.asset].bytes, before);
            f.execute(ProjectCommand::Redo).await;
            assert_eq!(f.session.state().working_copies[&f.asset].bytes, accepted);
            let revision = f.session.state().working_copies[&f.asset].revision;
            let remove = f.action(
                curve.target,
                "ui.plot_curve_remove",
                BTreeMap::from([(name("ui.series"), SemanticValue::Text(curve.id.to_string()))]),
                revision,
            );
            f.execute(remove).await;
            assert!(
                adapter
                    .decode_layout(&f.session.state().working_copies[&f.asset].bytes)
                    .unwrap()
                    .plot_curves
                    .is_empty()
            );
            f.execute(ProjectCommand::Undo).await;
            assert_eq!(f.session.state().working_copies[&f.asset].bytes, accepted);
            f.execute(ProjectCommand::SaveAll).await;
            let asset = f.asset;
            let mut reopened = ProjectResourceSession::open(
                f.session.into_storage(),
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(97000),
                Default::default(),
            )
            .await
            .unwrap();
            reopened
                .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
                .unwrap();
            assert_eq!(reopened.state().working_copies[&asset].bytes, accepted);
            assert!(!reopened.state().working_copies[&asset].dirty);
        });
    }
}

#[test]
fn complete_inline_copy_remaps_every_binding_identity_and_reopens() {
    use cell_project::ProjectDomainAdapter;
    let adapter = ui_editor::UiProjectAdapter::new();
    let source = document();
    let bytes = adapter.encode_layout(&source).unwrap();
    let original = &source.plot_curves[0];
    let copied = adapter
        .duplicate_document_with_identities(
            SystemIdGenerator.generate(),
            SystemIdGenerator.generate(),
            &bytes,
            &Default::default(),
        )
        .unwrap();
    let copy = adapter.decode_layout(&copied).unwrap();
    let curve = &copy.plot_curves[0];
    assert_ne!(curve.id, original.id);
    assert_ne!(curve.target, original.target);
    assert_ne!(curve.behavior_slot, original.behavior_slot);
    assert_ne!(curve.definition, original.definition);
    assert_ne!(curve.function, original.function);
    assert_ne!(curve.x, original.x);
    assert_ne!(curve.y, original.y);
    assert_ne!(curve.parameters, original.parameters);
    let attachment = copy.attachment.as_ref().unwrap();
    assert_eq!(curve.behavior_slot, attachment.slot_id);
    curve
        .validate_definition(attachment.source.inline_definition().unwrap())
        .unwrap();
    assert_eq!(adapter.encode_layout(&copy).unwrap(), copied);
    assert_eq!(adapter.encode_layout(&source).unwrap(), bytes);
}

#[test]
fn cold_and_warm_label_font_edits_preserve_the_full_plot_binding() {
    use cell_project::ProjectDomainAdapter;
    use cell_semantics::{SemanticActionRequest, SemanticValue};
    use ui_editor::layout_document::{ChildLink, StoredSlot};
    let adapter = ui_editor::UiProjectAdapter::new();
    let asset = SystemIdGenerator.generate();
    let mut doc = document();
    let plot = doc.root;
    let label = UiLayoutNode::new("Label");
    let label_id = label.id;
    let mut root = UiLayoutNode::new("GridPanel");
    root.children = vec![
        ChildLink {
            child: plot,
            public_slot: None,
            slot: StoredSlot::grid(0, 0),
        },
        ChildLink {
            child: label_id,
            public_slot: None,
            slot: StoredSlot::grid(1, 0),
        },
    ];
    doc.root = root.id;
    doc.nodes.insert(root.id, root);
    doc.nodes.insert(label_id, label);
    let original_curves = doc.plot_curves.clone();
    let mut bytes = adapter.encode_layout(&doc).unwrap();
    for (revision, size) in [(0, "24"), (1, "28")] {
        let action = SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            target: ui_editor::UiProjectAdapter::widget_reference(asset, label_id),
            operation: "ui.property_set".parse().unwrap(),
            arguments: BTreeMap::from([
                (
                    "ui.property_name".parse().unwrap(),
                    SemanticValue::Text("attribute.font-size".into()),
                ),
                (
                    "ui.property_value".parse().unwrap(),
                    SemanticValue::Text(size.into()),
                ),
            ]),
            expected_revision: Some(revision),
            dry_run: false,
        };
        let applied = adapter
            .apply_action(asset, &bytes, revision, &action)
            .unwrap();
        let reopened = adapter.decode_layout(&applied.bytes).unwrap();
        assert_eq!(reopened.plot_curves, original_curves);
        assert_eq!(reopened.nodes[&label_id].attributes["font-size"], size);
        bytes = applied.bytes;
    }
    let stats = adapter.font_edit_stats();
    assert_eq!(stats.sparse_edits, 2);
}

#[test]
fn shared_copy_remaps_function_identities_in_the_library_namespace_only_when_copied() {
    use cell_project::{
        ProjectDocumentIdentityMap, ProjectDomainAdapter, ProjectDomainAssetReference,
    };
    let adapter = ui_editor::UiProjectAdapter::new();
    let mut source = document();
    let original = source.plot_curves[0].clone();
    let source_library = SystemIdGenerator.generate();
    let copied_library: db::AssetId = SystemIdGenerator.generate();
    source.attachment.as_mut().unwrap().source = BehaviorSource::Shared {
        definition: original.definition,
        resource: ProjectDomainAssetReference {
            asset: source_library,
            expected_kind: Some(db::AssetKind::Custom("blueprint_library".into())),
            pinned_revision: None,
        },
    };
    let bytes = adapter.encode_layout(&source).unwrap();
    for internal in [false, true] {
        let identities = ProjectDocumentIdentityMap {
            assets: if internal {
                BTreeMap::from([(source_library, copied_library)])
            } else {
                BTreeMap::new()
            },
            ..Default::default()
        };
        let copied = adapter
            .duplicate_document_with_identities(
                SystemIdGenerator.generate(),
                SystemIdGenerator.generate(),
                &bytes,
                &identities,
            )
            .unwrap();
        let copy = adapter.decode_layout(&copied).unwrap();
        let curve = &copy.plot_curves[0];
        assert_ne!(curve.id, original.id);
        assert_ne!(curve.target, original.target);
        assert_ne!(curve.behavior_slot, original.behavior_slot);
        let BehaviorSource::Shared {
            resource,
            definition,
        } = &copy.attachment.as_ref().unwrap().source
        else {
            panic!("shared source became inline")
        };
        assert_eq!(*definition, curve.definition);
        if internal {
            assert_eq!(resource.asset, copied_library);
            assert_eq!(
                curve.definition,
                copied_behavior_identity(
                    copied_library.into_raw(),
                    "definition",
                    original.definition
                )
            );
            assert_eq!(
                curve.function,
                copied_behavior_identity(copied_library.into_raw(), "export", original.function)
            );
            assert_eq!(
                curve.x,
                copied_behavior_identity(copied_library.into_raw(), "port", original.x)
            );
            assert_eq!(
                curve.y,
                copied_behavior_identity(copied_library.into_raw(), "port", original.y)
            );
            for (port, variable) in &original.parameters {
                assert_eq!(
                    curve.parameters
                        [&copied_behavior_identity(copied_library.into_raw(), "port", *port)],
                    copied_behavior_identity(copied_library.into_raw(), "variable", *variable)
                );
            }
        } else {
            assert_eq!(resource.asset, source_library);
            assert_eq!(curve.definition, original.definition);
            assert_eq!(curve.function, original.function);
            assert_eq!(curve.parameters, original.parameters);
        }
    }
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn bound_plot_allows_geometry_but_keeps_numeric_and_signature_edits_on_full_reducer() {
    use cell_project::ProjectDomainAdapter;
    use cell_semantics::{SemanticActionRequest, SemanticValue};
    let adapter = ui_editor::UiProjectAdapter::new();
    let asset = SystemIdGenerator.generate();
    let mut doc = document();
    let bytes = adapter.encode_layout(&doc).unwrap();
    let state = adapter.open_working_state(asset, &bytes).unwrap().unwrap();
    let definition = doc
        .attachment
        .as_ref()
        .unwrap()
        .inline_definition()
        .unwrap();
    let graph = &definition.graphs[0];
    let target = blueprint_editor::GraphTarget::Definition {
        definition: definition.id,
        graph: graph.id,
    };
    let request = |target, operation: &str, arguments| SemanticActionRequest {
        request_id: SystemIdGenerator.generate(),
        target,
        operation: operation.parse().unwrap(),
        arguments,
        expected_revision: Some(0),
        dry_run: false,
    };
    let movement = request(
        blueprint_editor::node_semantic_ref(asset.into_raw(), target, graph.data.nodes[0].id),
        "blueprint.node_move",
        BTreeMap::from([
            (
                "blueprint.position_x".parse().unwrap(),
                SemanticValue::Number(13.),
            ),
            (
                "blueprint.position_y".parse().unwrap(),
                SemanticValue::Number(27.),
            ),
        ]),
    );
    let edit = state.prepare_action(asset, 0, &movement).unwrap().unwrap();
    let moved = state.transition(&edit.delta, false).unwrap();
    let moved_doc = adapter.decode_layout(&moved.encode()).unwrap();
    assert_eq!(moved_doc.plot_curves, doc.plot_curves);
    assert_eq!(moved.transition(&edit.delta, true).unwrap().encode(), bytes);
    let variable = definition.variables[0].id;
    let variable_target = blueprint_editor::behavior::member_ref(
        asset.into_raw(),
        definition.id,
        "variables",
        variable,
    );
    let default_edit = request(
        variable_target.clone(),
        "behavior.variable_set",
        BTreeMap::from([(
            "behavior.value".parse().unwrap(),
            blueprint_editor::behavior::author_value_semantic(&AuthorValue::Number(2.)),
        )]),
    );
    assert!(
        state
            .prepare_action(asset, 0, &default_edit)
            .unwrap()
            .is_none()
    );
    let changed = adapter
        .apply_action(asset, &bytes, 0, &default_edit)
        .unwrap();
    let changed_doc = adapter.decode_layout(&changed.bytes).unwrap();
    assert_eq!(changed_doc.plot_curves, doc.plot_curves);
    assert_eq!(
        changed_doc
            .attachment
            .as_ref()
            .unwrap()
            .inline_definition()
            .unwrap()
            .variables[0]
            .default,
        AuthorValue::Number(2.)
    );
    let incompatible_type = request(
        variable_target,
        "behavior.variable_set",
        BTreeMap::from([(
            "behavior.type".parse().unwrap(),
            SemanticValue::Text("boolean".into()),
        )]),
    );
    assert!(
        state
            .prepare_action(asset, 0, &incompatible_type)
            .unwrap()
            .is_none()
    );
    assert!(
        adapter
            .apply_action(asset, &bytes, 0, &incompatible_type)
            .is_err()
    );
    let impure_function = request(
        blueprint_editor::behavior::member_ref(
            asset.into_raw(),
            definition.id,
            "interfaces",
            definition.interfaces[0].id,
        ),
        "behavior.interface_set",
        BTreeMap::from([("behavior.pure".parse().unwrap(), SemanticValue::Bool(false))]),
    );
    assert!(
        state
            .prepare_action(asset, 0, &impure_function)
            .unwrap()
            .is_none()
    );
    assert!(
        adapter
            .apply_action(asset, &bytes, 0, &impure_function)
            .is_err()
    );
    assert_eq!(
        adapter.decode_layout(&bytes).unwrap(),
        doc,
        "failed candidates do not mutate source"
    );
    doc.plot_curves.clear();
    let unbound = adapter.encode_layout(&doc).unwrap();
    assert!(
        adapter
            .open_working_state(asset, &unbound)
            .unwrap()
            .is_some()
    );
}
