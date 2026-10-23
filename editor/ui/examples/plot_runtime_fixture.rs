//! QA-only ordinary Blueprint function and UI handlers; no product authoring shortcuts.
#[cfg(not(target_arch = "wasm32"))]
mod native {
    use blueprint_definition::*;
    use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
    use cell_ui::plot::*;
    use std::collections::BTreeMap;
    use ui_editor::layout_document::*;
    type Wire = (GraphId, NodeId, String, NodeId, String);
    fn wire(
        wires: &mut Vec<Wire>,
        g: GraphId,
        from: NodeId,
        out: impl Into<String>,
        to: NodeId,
        input: impl Into<String>,
    ) {
        wires.push((g, from, out.into(), to, input.into()));
    }
    fn node(template: NodeTemplate, property: NodeProperty) -> NodeData {
        let mut n = NodeData::new(SystemIdGenerator.generate(), template);
        n.property = property;
        n
    }
    fn document() -> LayoutDocument {
        let root = UiLayoutNode::new("VBox");
        let mut doc = LayoutDocument::new("P4 Runtime Plot QA", root);
        let mut label = UiLayoutNode::new("Label");
        label.text = "Plot runtime QA — a*x*x".into();
        label.attributes.insert("font-size".into(), "22".into());
        let mut formula = UiLayoutNode::new("MathFormula");
        formula.text = "y=(1)x^2".into();
        formula.attributes.insert("font-size".into(), "28".into());
        let mut slider = UiLayoutNode::new("Slider");
        let mut input = UiLayoutNode::new("InputNumber");
        for widget in [&mut slider, &mut input] {
            widget.attributes.extend(BTreeMap::from([
                ("min".into(), "-4".into()),
                ("max".into(), "4".into()),
                ("step".into(), "0.25".into()),
                ("value".into(), "1".into()),
            ]));
        }
        let mut plot = UiLayoutNode::new("Plot");
        plot.attributes.extend(BTreeMap::from([
            ("x-min".into(), "-4".into()),
            ("x-max".into(), "4".into()),
            ("y-min".into(), "-8".into()),
            ("y-max".into(), "8".into()),
        ]));
        let mut reset = UiLayoutNode::new("Button");
        reset.text = "重置系数 a=1".into();
        let mut reset_view = UiLayoutNode::new("Button");
        reset_view.text = "复位视图".into();
        let mut nav_x = UiLayoutNode::new("Button");
        nav_x.text = "仅 X 平移与缩放".into();
        let mut nav_both = UiLayoutNode::new("Button");
        nav_both.text = "双轴平移与缩放".into();
        let (reset_id, reset_view_id, nav_x_id, nav_both_id) =
            (reset.id, reset_view.id, nav_x.id, nav_both.id);
        let (formula_id, slider_id, input_id, plot_id) = (formula.id, slider.id, input.id, plot.id);
        for (widget, height, grow) in [
            (label, 32., 0.),
            (formula, 52., 0.),
            (slider, 36., 0.),
            (input, 36., 0.),
            (reset, 32., 0.),
            (reset_view, 32., 0.),
            (nav_x, 32., 0.),
            (nav_both, 32., 0.),
            (plot, 0., 1.),
        ] {
            let mut item = StoredItemLayout::default();
            item.width = StoredLength::Percent(1.);
            item.height = if grow > 0. {
                StoredLength::Auto
            } else {
                StoredLength::Pixels(height)
            };
            doc.nodes
                .get_mut(&doc.root)
                .unwrap()
                .children
                .push(ChildLink {
                    child: widget.id,
                    public_slot: None,
                    slot: StoredSlot::Linear {
                        item,
                        grow,
                        cross_align: StoredAlign::Stretch,
                    },
                });
            doc.nodes.insert(widget.id, widget);
        }
        let mut d = BlueprintDefinition::new(SystemIdGenerator.generate());
        let a = SystemIdGenerator.generate();
        d.variables.push(VariableDeclaration {
            id: a,
            name: "a".into(),
            data_type: PinType::Number,
            default: AuthorValue::Number(1.),
        });
        let graph = SystemIdGenerator.generate();
        let function = SystemIdGenerator.generate();
        let x = SystemIdGenerator.generate();
        let coefficient = SystemIdGenerator.generate();
        let y = SystemIdGenerator.generate();
        d.interfaces.push(InterfaceDeclaration {
            id: function,
            name: "f(x,a)=a*x*x".into(),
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
                    id: coefficient,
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
        let entry = node(
            NodeTemplate::FunctionEntry,
            NodeProperty::Export(Some(function)),
        );
        let square = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::Multiply);
        let multiply = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::Multiply);
        let ret = node(NodeTemplate::Return, NodeProperty::Export(Some(function)));
        let mut wires = vec![];
        wire(&mut wires, graph, entry.id, "then", ret.id, "exec");
        wire(&mut wires, graph, entry.id, x.to_string(), square.id, "a");
        wire(&mut wires, graph, entry.id, x.to_string(), square.id, "b");
        wire(&mut wires, graph, square.id, "result", multiply.id, "a");
        wire(
            &mut wires,
            graph,
            entry.id,
            coefficient.to_string(),
            multiply.id,
            "b",
        );
        wire(
            &mut wires,
            graph,
            multiply.id,
            "result",
            ret.id,
            y.to_string(),
        );
        d.graphs.push(GraphDefinition {
            id: graph,
            name: "Pure parabola".into(),
            locals: vec![],
            data: GraphData {
                nodes: vec![entry, square, multiply, ret],
                connections: vec![],
                presentation: Default::default(),
            },
        });
        let mut slot = BehaviorSlot::default();
        let mut bindings = BTreeMap::new();
        for (name, id) in [
            ("formula", formula_id),
            ("slider", slider_id),
            ("number", input_id),
            ("plot", plot_id),
            ("reset", reset_id),
            ("reset_view", reset_view_id),
            ("nav_x", nav_x_id),
            ("nav_both", nav_both_id),
        ] {
            let binding = SystemIdGenerator.generate();
            d.bindings.push(BindingDeclaration {
                id: binding,
                name: name.into(),
                kind: BindingKind::LocalTarget,
            });
            slot.targets
                .insert(binding, cell_ui::UiBehaviorTarget::Widget { node: id });
            bindings.insert(name, binding);
        }
        for (name, target, reset) in [
            ("Slider", bindings["slider"], false),
            ("Number", bindings["number"], false),
            ("Reset a", bindings["reset"], true),
        ] {
            let host_event = if reset {
                "ui.activate"
            } else {
                "ui.value_changed"
            };
            let graph = SystemIdGenerator.generate();
            let event = SystemIdGenerator.generate();
            let value = SystemIdGenerator.generate();
            let begin = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::BeginPlay);
            d.events.push(EventDeclaration {
                id: event,
                name: format!("{name} coefficient changed"),
                host_event: Some(host_event.into()),
                entry: Some(begin.id),
                parameters: if reset {
                    vec![]
                } else {
                    vec![PortDeclaration {
                        id: value,
                        name: "value".into(),
                        data_type: PinType::Number,
                    }]
                },
            });
            d.handlers.push(EventHandlerDeclaration {
                id: SystemIdGenerator.generate(),
                event,
                graph,
                entry: begin.id,
                target: Some(target),
                host_event: host_event.into(),
            });
            let set = node(NodeTemplate::SetVariable, NodeProperty::Variable(Some(a)));
            let slider_ref = node(
                NodeTemplate::GetBinding,
                NodeProperty::Binding(Some(bindings["slider"])),
            );
            let number_ref = node(
                NodeTemplate::GetBinding,
                NodeProperty::Binding(Some(bindings["number"])),
            );
            let formula_ref = node(
                NodeTemplate::GetBinding,
                NodeProperty::Binding(Some(bindings["formula"])),
            );
            let set_slider = node(
                NodeTemplate::HostCommand,
                NodeProperty::HostCall(HostCallProperty {
                    operation: Some(HostOperation::UiSetValue),
                    version: 1,
                }),
            );
            let set_number = node(
                NodeTemplate::HostCommand,
                NodeProperty::HostCall(HostCallProperty {
                    operation: Some(HostOperation::UiSetValue),
                    version: 1,
                }),
            );
            let string = node(NodeTemplate::Convert, NodeProperty::Type(PinType::String));
            let formatted = node(
                NodeTemplate::FormatText,
                NodeProperty::Text("y=({0})x^2".into()),
            );
            let text = node(NodeTemplate::Convert, NodeProperty::Type(PinType::Text));
            let set_formula = node(
                NodeTemplate::HostCommand,
                NodeProperty::HostCall(HostCallProperty {
                    operation: Some(HostOperation::UiSetText),
                    version: 1,
                }),
            );
            for (from, out, to, input) in [
                (begin.id, "then", set.id, "exec"),
                (set.id, "then", set_slider.id, "exec"),
                (set_slider.id, "then", set_number.id, "exec"),
                (set_number.id, "then", set_formula.id, "exec"),
                (set.id, "out", set_slider.id, "value"),
                (set.id, "out", set_number.id, "value"),
                (slider_ref.id, "out", set_slider.id, "target"),
                (number_ref.id, "out", set_number.id, "target"),
                (formula_ref.id, "out", set_formula.id, "target"),
                (set.id, "out", string.id, "value"),
                (string.id, "out", formatted.id, "arg0"),
                (formatted.id, "out", text.id, "value"),
                (text.id, "out", set_formula.id, "value"),
            ] {
                wire(&mut wires, graph, from, out, to, input);
            }
            let reset_value = node(NodeTemplate::Float, NodeProperty::Float(1.));
            if reset {
                wire(&mut wires, graph, reset_value.id, "value", set.id, "value");
            } else {
                wire(
                    &mut wires,
                    graph,
                    begin.id,
                    value.to_string(),
                    set.id,
                    "value",
                );
            }
            d.graphs.push(GraphDefinition {
                id: graph,
                name: format!("{name} → a / widgets / formula"),
                locals: vec![],
                data: GraphData {
                    nodes: vec![
                        begin,
                        set,
                        slider_ref,
                        number_ref,
                        formula_ref,
                        set_slider,
                        set_number,
                        string,
                        formatted,
                        text,
                        set_formula,
                        reset_value,
                    ],
                    connections: vec![],
                    presentation: Default::default(),
                },
            });
        }
        for (name, target, navigation) in [
            ("Reset Plot view", bindings["reset_view"], None),
            ("X navigation", bindings["nav_x"], Some("x")),
            ("Both navigation", bindings["nav_both"], Some("both")),
        ] {
            let graph = SystemIdGenerator.generate();
            let event = SystemIdGenerator.generate();
            let begin = NodeData::new(SystemIdGenerator.generate(), NodeTemplate::BeginPlay);
            d.events.push(EventDeclaration {
                id: event,
                name: name.into(),
                host_event: Some("ui.activate".into()),
                entry: Some(begin.id),
                parameters: vec![],
            });
            d.handlers.push(EventHandlerDeclaration {
                id: SystemIdGenerator.generate(),
                event,
                graph,
                entry: begin.id,
                target: Some(target),
                host_event: "ui.activate".into(),
            });
            let receiver = node(
                NodeTemplate::GetBinding,
                NodeProperty::Binding(Some(bindings["plot"])),
            );
            let command = node(
                NodeTemplate::HostCommand,
                NodeProperty::HostCall(HostCallProperty {
                    operation: Some(if navigation.is_some() {
                        HostOperation::UiPlotSetNavigation
                    } else {
                        HostOperation::UiPlotResetView
                    }),
                    version: 1,
                }),
            );
            wire(&mut wires, graph, begin.id, "then", command.id, "exec");
            wire(&mut wires, graph, receiver.id, "out", command.id, "target");
            let mut constants = vec![];
            if let Some(axes) = navigation {
                for (key, value) in [
                    ("pan_axes", axes),
                    ("zoom_axes", axes),
                    ("aspect", "independent"),
                ] {
                    let constant = node(NodeTemplate::Name, NodeProperty::Text(value.into()));
                    wire(&mut wires, graph, constant.id, "value", command.id, key);
                    constants.push(constant);
                }
            }
            let mut nodes = vec![begin, receiver, command];
            nodes.extend(constants);
            d.graphs.push(GraphDefinition {
                id: graph,
                name: name.into(),
                locals: vec![],
                data: GraphData {
                    nodes,
                    connections: vec![],
                    presentation: Default::default(),
                },
            });
        }
        let main = d.handlers[0].graph;
        d.main_event_graph = Some(main);
        for handler in &mut d.handlers {
            handler.graph = main;
        }
        for wire in &mut wires {
            if wire.0 != graph {
                wire.0 = main;
            }
        }
        let mut merged = d.graphs.remove(1);
        while d.graphs.len() > 1 {
            merged.data.nodes.extend(d.graphs.remove(1).data.nodes);
        }
        d.graphs.push(merged);
        use blueprint_editor::behavior::BehaviorHost;
        let specs = blueprint_editor::StandaloneBehaviorHost.host_operation_specs();
        let signatures =
            blueprint_editor::program_compiler::host_signatures_for_definition(&d, &specs).unwrap();
        for gi in 0..d.graphs.len() {
            for ni in 0..d.graphs[gi].data.nodes.len() {
                let mut n = d.graphs[gi].data.nodes[ni].clone();
                if n.template.requires_definition_context() || n.template == NodeTemplate::BeginPlay
                {
                    n.dynamic_pins = node_signature(&d, d.graphs[gi].id, &n, &signatures).unwrap();
                    let ns = NamespacedIdGenerator::new(*n.id.as_raw());
                    n.pins = n
                        .dynamic_pins
                        .iter()
                        .map(|pin| ns.derive(format!("pin/{}", pin.id)))
                        .collect();
                    d.graphs[gi].data.nodes[ni] = n;
                }
            }
        }
        for (g, from, out, to, input) in wires {
            let graph = d.graphs.iter_mut().find(|graph| graph.id == g).unwrap();
            let pin = |id, key: &str| {
                let node = graph.data.nodes.iter().find(|node| node.id == id).unwrap();
                node.pins[(0..node.pin_count())
                    .find(|index| node.pin(*index).unwrap().id == key)
                    .unwrap()]
            };
            let edge = ConnectionData {
                from_node: from,
                from_pin: pin(from, &out),
                to_node: to,
                to_pin: pin(to, &input),
            };
            graph.data.connections.push(edge);
        }
        d.validate(Default::default()).unwrap();
        let slot_id = SystemIdGenerator.generate();
        let definition = d.id;
        doc.attachment = Some(BehaviorAttachment::from_inline(
            slot_id,
            EmbeddedBehavior {
                definition: d,
                slot,
            },
        ));
        doc.plot_curves.push(PlotCurveBinding {
            version: PLOT_BINDING_VERSION,
            id: SystemIdGenerator.generate(),
            target: plot_id,
            behavior_slot: slot_id,
            definition,
            function,
            x,
            y,
            valid: None,
            parameters: BTreeMap::from([(coefficient, a)]),
            label: "a*x*x".into(),
            color: [0.25, 0.65, 0.95, 1.],
            domain: None,
        });
        doc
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
        use cell_storage::{DesktopFsStorage, StorageScheme};
        use db::{AssetKind, AssetPath, AssetRecord, ProjectId, ResourceCatalog};
        use ui_editor::UiProjectAdapter;

        struct Fixture {
            principal: PrincipalContext,
            ids: SequenceIdGenerator,
            asset: db::AssetId,
            session: ProjectResourceSession<DesktopFsStorage, SequenceIdGenerator>,
        }

        impl Fixture {
            async fn new(root: &std::path::Path) -> Self {
                Self::with_adapter(UiProjectAdapter::new(), root).await
            }
            async fn with_adapter(adapter: UiProjectAdapter, root: &std::path::Path) -> Self {
                let mut ids = SequenceIdGenerator::new(1_000);
                let project = ids.generate::<ProjectId>();
                let asset = ids.generate();
                let principal = PrincipalContext::new(
                    cell_id::NamespacedIdGenerator::new(project.into_raw())
                        .derive("desktop-local-owner"),
                );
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
                    "project.view",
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
                let workspace = db::ProjectWorkspace::create(root, {
                    let mut manifest = db::ProjectManifest::new(project, "Plot P4 Runtime QA");
                    manifest.set_entrypoint("main", asset);
                    manifest
                })
                .unwrap();
                let storage = DesktopFsStorage::builder()
                    .mount(StorageScheme::Project, workspace.layout().root())
                    .build()
                    .unwrap();
                let state =
                    ProjectResourceState::new(catalog, BTreeMap::from([("main".into(), asset)]))
                        .unwrap();
                let mut session = ProjectResourceSession::create(
                    storage,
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
                    label: match &command {
                        ProjectCommand::ReplaceAssetContent { .. } => "更新课件正文",
                        ProjectCommand::ApplySemanticAction { .. } => "编辑课件",
                        ProjectCommand::SaveAll => "保存课件",
                        _ => "课件项目操作",
                    }
                    .into(),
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

        pub async fn inspect(root: &std::path::Path) {
            let desktop =
                cell_project::DesktopProjectSession::open(root, ProjectAccessMode::ReadOnly)
                    .await
                    .unwrap();
            let adapter = UiProjectAdapter::new();
            desktop
                .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
                .unwrap();
            let mut reports = vec![];
            for asset in desktop
                .current_catalog()
                .assets
                .values()
                .filter(|asset| asset.kind == AssetKind::Custom("ui".into()))
            {
                let saved = desktop.read_domain_document(asset.id).unwrap();
                let document = adapter.decode_layout(&saved.bytes).unwrap();
                reports.push(serde_json::json!({ "asset": asset.id, "dirty": saved.dirty,
                    "curves": document.plot_curves,
                    "plots": document.nodes.values().filter(|node| node.tag == "Plot").map(|node| serde_json::json!({"node":node.id,"attributes":node.attributes})).collect::<Vec<_>>() }));
            }
            println!(
                "{}",
                serde_json::json!({"official_desktop_readonly_open":true,"project":root,"documents":reports})
            );
        }

        pub async fn run(root: &std::path::Path) {
            let mut f = Fixture::new(root).await;
            let adapter = UiProjectAdapter::new();
            let mut document = super::document();
            let curve = document.plot_curves.remove(0);
            f.execute(ProjectCommand::ReplaceAssetContent {
                asset: f.asset,
                role: "content".into(),
                bytes: adapter.encode_layout(&document).unwrap(),
            })
            .await;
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
            f.execute(command).await;
            assert_eq!(f.session.history_state().undo_len, history + 1);
            let accepted = f.session.state().working_copies[&f.asset].bytes.clone();
            assert_eq!(
                adapter.decode_layout(&accepted).unwrap().plot_curves,
                vec![curve.clone()]
            );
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
            assert_eq!(reopened.state().entrypoints.get("main"), Some(&asset));
            drop(reopened);
            let desktop =
                cell_project::DesktopProjectSession::open(root, ProjectAccessMode::ReadOnly)
                    .await
                    .expect(
                        "the official Desktop project opener must accept the generated project",
                    );
            desktop
                .register_domain_adapter(Arc::new(UiProjectAdapter::new()))
                .unwrap();
            assert_eq!(desktop.manifest().settings().main, Some(asset));
            let official_document = desktop.read_domain_document(asset).unwrap();
            assert_eq!(official_document.bytes, accepted);
            assert!(!official_document.dirty);
            assert!(root.join(".cell/HEAD.json").is_file());
            assert!(!root.join(".cell/.cell/HEAD.json").exists());
            println!(
                "{}",
                serde_json::json!({"project":root,"asset":asset,"plot":curve.target,"function":curve.function,"series":curve.id,"command_transactions":1,"reopen_equal":true,"official_desktop_readonly_open":true,"official_document_equal":true})
            );
        }
    }

    pub fn run() {
        let mut arguments = std::env::args_os().skip(1);
        if arguments
            .next()
            .is_some_and(|argument| argument == "--inspect")
        {
            let root = std::path::PathBuf::from(
                arguments.next().expect("--inspect <existing project.cell>"),
            );
            assert!(root.starts_with("/Volumes/App/codex/cell-plot/p4/qa"));
            pollster::block_on(session_commands::inspect(&root));
            return;
        }
        let root = std::path::PathBuf::from(std::env::args_os().nth(1).expect(
            "usage: plot_runtime_fixture <new /Volumes/App/codex/cell-plot/p4/qa/name.cell>",
        ));
        assert!(root.starts_with("/Volumes/App/codex/cell-plot/p4/qa"));
        assert!(!root.exists(), "QA project destination must be new");
        std::fs::create_dir_all(root.parent().unwrap()).unwrap();
        pollster::block_on(session_commands::run(&root));
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::run();
}
#[cfg(target_arch = "wasm32")]
fn main() {
    panic!("plot_runtime_fixture requires Native filesystem storage");
}
