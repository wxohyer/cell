//! Author graph recipe. Produces ordinary editable nodes and connections.
use blueprint_definition::*;
use cell_id::{IdGeneratorExt, NamespacedIdGenerator, SystemIdGenerator};
use std::collections::BTreeMap;
#[derive(Clone)]
pub struct Out(pub NodeId, pub String);
pub struct GraphRecipe {
    pub definition: BlueprintDefinition,
    pub slot: BehaviorSlot<cell_project::ProjectDomainAssetReference, cell_ui::UiBehaviorTarget>,
    pub graph: GraphId,
    pub flow: Option<Out>,
    wires: Vec<(GraphId, Out, NodeId, String)>,
    section: f32,
    count: usize,
}
impl GraphRecipe {
    pub fn new() -> Self {
        let definition = BlueprintDefinition::new(SystemIdGenerator.generate());
        let mut s = Self {
            definition,
            slot: Default::default(),
            graph: SystemIdGenerator.generate(),
            flow: None,
            wires: Vec::new(),
            section: 0.,
            count: 0,
        };
        s.definition.main_event_graph = Some(s.graph);
        s.definition.graphs.push(GraphDefinition {
            id: s.graph,
            name: "课堂交互：输入 → 校验 → 参数 → 展示".into(),
            locals: vec![],
            data: Default::default(),
        });
        s
    }
    pub fn graph_data(&mut self) -> &mut GraphData {
        &mut self
            .definition
            .graphs
            .iter_mut()
            .find(|g| g.id == self.graph)
            .unwrap()
            .data
    }
    pub fn add(&mut self, template: NodeTemplate, property: NodeProperty, title: &str) -> NodeId {
        let mut node = NodeData::new(SystemIdGenerator.generate(), template);
        node.property = if matches!(property, NodeProperty::None) {
            NodeProperty::for_template(template)
        } else {
            property
        };
        node.title = title.into();
        let id = node.id;
        let position = [
            (self.count % 7) as f32 * 320.,
            self.section + (self.count / 7) as f32 * 300.,
        ];
        self.count += 1;
        self.graph_data()
            .presentation
            .nodes
            .insert(id, NodePresentation::for_node(&node, position));
        self.graph_data().nodes.push(node);
        id
    }
    pub fn remove_wire(&mut self, from: NodeId, to: NodeId, key: &str) {
        self.wires
            .retain(|(_, o, t, k)| !(o.0 == from && *t == to && k == key));
    }
    pub fn wire(&mut self, from: Out, to: NodeId, key: impl Into<String>) {
        self.wires.push((self.graph, from, to, key.into()));
    }
    pub fn float(&mut self, v: f64) -> Out {
        Out(
            self.add(NodeTemplate::Float, NodeProperty::Float(v), "数值"),
            "value".into(),
        )
    }
    pub fn int(&mut self, v: i64) -> Out {
        Out(
            self.add(NodeTemplate::Integer, NodeProperty::Integer(v), "选项"),
            "value".into(),
        )
    }
    pub fn boolean(&mut self, v: bool) -> Out {
        Out(
            self.add(NodeTemplate::Boolean, NodeProperty::Boolean(v), "开关"),
            "value".into(),
        )
    }
    pub fn string(&mut self, v: &str) -> Out {
        Out(
            self.add(NodeTemplate::String, NodeProperty::Text(v.into()), "文本"),
            "value".into(),
        )
    }
    pub fn name(&mut self, v: &str) -> Out {
        Out(
            self.add(NodeTemplate::Name, NodeProperty::Text(v.into()), "策略"),
            "value".into(),
        )
    }
    pub fn color(&mut self, v: [f32; 4]) -> Out {
        Out(
            self.add(NodeTemplate::Color, NodeProperty::Color(v), "标记颜色"),
            "value".into(),
        )
    }
    pub fn variable(&mut self, name: &str, ty: PinType, default: AuthorValue) -> VariableId {
        let id = SystemIdGenerator.generate();
        self.definition.variables.push(VariableDeclaration {
            id,
            name: name.into(),
            data_type: ty,
            default,
        });
        id
    }
    pub fn get(&mut self, id: VariableId) -> Out {
        Out(
            self.add(
                NodeTemplate::GetVariable,
                NodeProperty::Variable(Some(id)),
                "读取已接受参数",
            ),
            "out".into(),
        )
    }
    pub fn effect(&mut self, node: NodeId) {
        if let Some(flow) = self.flow.take() {
            self.wire(flow, node, "exec");
        }
        self.flow = Some(Out(node, "then".into()));
    }
    pub fn set(&mut self, id: VariableId, value: Out) {
        let node = self.add(
            NodeTemplate::SetVariable,
            NodeProperty::Variable(Some(id)),
            "确认运行参数",
        );
        self.wire(value, node, "value");
        self.effect(node);
    }
    pub fn convert(&mut self, value: Out, ty: PinType) -> Out {
        let id = self.add(NodeTemplate::Convert, NodeProperty::Type(ty), "显示值转换");
        self.wire(value, id, "value");
        Out(id, "out".into())
    }
    pub fn binary(&mut self, template: NodeTemplate, a: Out, b: Out) -> Out {
        let id = self.add(template, NodeProperty::None, "显式运算");
        self.wire(a, id, "a");
        self.wire(b, id, "b");
        Out(id, "result".into())
    }
    pub fn compare(&mut self, mode: CompareMode, a: Out, b: Out) -> Out {
        let id = self.add(
            NodeTemplate::Compare,
            NodeProperty::Comparison(mode),
            "条件",
        );
        self.wire(a, id, "a");
        self.wire(b, id, "b");
        Out(id, "result".into())
    }
    pub fn branch(&mut self, condition: Out) -> (Out, Out) {
        let id = self.add(NodeTemplate::Branch, NodeProperty::None, "校验后决定");
        self.wire(condition, id, "condition");
        if let Some(flow) = self.flow.take() {
            self.wire(flow, id, "exec");
        }
        (Out(id, "true".into()), Out(id, "false".into()))
    }
    pub fn bind(&mut self, label: &str, node: cell_ui::UiNodeId) -> BindingId {
        let id = SystemIdGenerator.generate();
        self.definition.bindings.push(BindingDeclaration {
            id,
            name: label.into(),
            kind: BindingKind::LocalTarget,
        });
        self.slot
            .targets
            .insert(id, cell_ui::UiBehaviorTarget::Widget { node });
        id
    }
    pub fn receiver(&mut self, id: BindingId) -> Out {
        Out(
            self.add(
                NodeTemplate::GetBinding,
                NodeProperty::Binding(Some(id)),
                "目标控件",
            ),
            "out".into(),
        )
    }
    pub fn host(&mut self, op: HostOperation, target: BindingId, args: Vec<(&str, Out)>) -> NodeId {
        let receiver = self.receiver(target);
        let id = self.add(
            NodeTemplate::HostCommand,
            NodeProperty::HostCall(HostCallProperty {
                operation: Some(op),
                version: 1,
            }),
            op.identifier(),
        );
        self.wire(receiver, id, "target");
        for (key, value) in args {
            self.wire(value, id, key);
        }
        self.effect(id);
        id
    }
    pub fn text(&mut self, target: BindingId, value: Out) {
        let text = self.convert(value, PinType::Text);
        self.host(HostOperation::UiSetText, target, vec![("value", text)]);
    }
    pub fn value(&mut self, target: BindingId, value: Out) {
        self.host(HostOperation::UiSetValue, target, vec![("value", value)]);
    }
    pub fn visible(&mut self, target: BindingId, value: bool) {
        let value = self.boolean(value);
        self.host(HostOperation::UiSetVisible, target, vec![("value", value)]);
    }
    pub fn call(
        &mut self,
        library: &str,
        function: &str,
        args: Vec<(&str, Out)>,
    ) -> BTreeMap<String, Out> {
        use blueprint_definition::function_library::{CallablePortRole, derive_port_id};
        let catalog = cell_player::functions::builtin::catalog()
            .iter()
            .find(|e| e.library.id == library && e.reference.identity.function_id == function)
            .unwrap();
        let import = if let Some(i) = self
            .definition
            .library_imports
            .iter_mut()
            .find(|i| i.library.id == library)
        {
            if !i.callables.contains(&catalog.reference) {
                i.callables.push(catalog.reference.clone());
            }
            i.id
        } else {
            let id = SystemIdGenerator.generate();
            self.definition.library_imports.push(LibraryImport {
                id,
                reference_owner: None,
                library: (*catalog.library).clone(),
                callables: vec![catalog.reference.clone()],
                package_source: None,
            });
            id
        };
        let node = self.add(
            NodeTemplate::LibraryCall,
            NodeProperty::LibraryCall(LibraryCallProperty {
                import: Some(import),
                function_id: function.into(),
                ..Default::default()
            }),
            function,
        );
        let spec = catalog
            .library
            .functions
            .iter()
            .find(|f| f.id == function)
            .unwrap();
        for (key, value) in args {
            let port = derive_port_id(
                catalog.library.namespace,
                function,
                CallablePortRole::Input,
                key,
            )
            .unwrap();
            self.wire(value, node, port.to_string());
        }
        spec.outputs
            .iter()
            .map(|p| {
                (
                    p.key.clone(),
                    Out(
                        node,
                        derive_port_id(
                            catalog.library.namespace,
                            function,
                            CallablePortRole::Output,
                            &p.key,
                        )
                        .unwrap()
                        .to_string(),
                    ),
                )
            })
            .collect()
    }
    pub fn event(
        &mut self,
        name: &str,
        host: &str,
        target: Option<BindingId>,
        ty: Option<PinType>,
    ) -> Option<Out> {
        self.graph = self.definition.main_event_graph.unwrap();
        self.section += (((self.count + 6) / 7) as f32 * 400.).max(1800.);
        self.count = 0;
        let entry = self.add(NodeTemplate::BeginPlay, NodeProperty::None, name);
        let event = SystemIdGenerator.generate();
        let port: PortId = SystemIdGenerator.generate();
        self.definition.events.push(EventDeclaration {
            id: event,
            name: name.into(),
            host_event: Some(host.into()),
            entry: Some(entry),
            parameters: ty
                .map(|data_type| {
                    vec![PortDeclaration {
                        id: port,
                        name: "value".into(),
                        data_type,
                    }]
                })
                .unwrap_or_default(),
        });
        self.definition.handlers.push(EventHandlerDeclaration {
            id: SystemIdGenerator.generate(),
            event,
            graph: self.graph,
            entry,
            target,
            host_event: host.into(),
        });
        self.flow = Some(Out(entry, "then".into()));
        ty.map(|_| Out(entry, port.to_string()))
    }
    pub fn event_fields(
        &mut self,
        title: &str,
        host: &str,
        target: BindingId,
        fields: &[(&str, PinType)],
    ) -> BTreeMap<String, Out> {
        self.event(title, host, Some(target), None);
        let entry = self.flow.as_ref().unwrap().0;
        let ports: Vec<_> = fields
            .iter()
            .map(|(name, data_type)| PortDeclaration {
                id: SystemIdGenerator.generate(),
                name: (*name).into(),
                data_type: *data_type,
            })
            .collect();
        let outputs = ports
            .iter()
            .map(|p| (p.name.clone(), Out(entry, p.id.to_string())))
            .collect();
        self.definition.events.last_mut().unwrap().parameters = ports;
        outputs
    }
    pub fn pure(
        &mut self,
        name: &str,
        params: &[&str],
        has_valid: bool,
    ) -> (ExportId, Vec<PortId>, Vec<PortId>, Out, NodeId) {
        let graph = SystemIdGenerator.generate();
        let export = SystemIdGenerator.generate();
        let inputs: Vec<_> = params
            .iter()
            .map(|name| PortDeclaration {
                id: SystemIdGenerator.generate(),
                name: (*name).into(),
                data_type: PinType::Number,
            })
            .collect();
        let outputs: Vec<_> = std::iter::once(PortDeclaration {
            id: SystemIdGenerator.generate(),
            name: "y".into(),
            data_type: PinType::Number,
        })
        .chain(has_valid.then(|| PortDeclaration {
            id: SystemIdGenerator.generate(),
            name: "valid".into(),
            data_type: PinType::Boolean,
        }))
        .collect();
        let ins = inputs.iter().map(|p| p.id).collect();
        let outs = outputs.iter().map(|p| p.id).collect();
        self.definition.interfaces.push(InterfaceDeclaration {
            id: export,
            name: name.into(),
            kind: InterfaceKind::Function,
            purity: FunctionPurity::Pure,
            visibility: InterfaceVisibility::Private,
            inputs,
            outputs,
            graph: Some(graph),
            variable: None,
            event: None,
        });
        self.definition.graphs.push(GraphDefinition {
            id: graph,
            name: name.into(),
            locals: vec![],
            data: Default::default(),
        });
        self.graph = graph;
        self.count = 0;
        self.section = 0.;
        let entry = self.add(
            NodeTemplate::FunctionEntry,
            NodeProperty::Export(Some(export)),
            "自变量与显式系数",
        );
        let ret = self.add(
            NodeTemplate::Return,
            NodeProperty::Export(Some(export)),
            "函数值",
        );
        self.wire(Out(entry, "then".into()), ret, "exec");
        self.flow = None;
        (export, ins, outs, Out(entry, String::new()), ret)
    }
    pub fn call_vars(
        &mut self,
        function: &str,
        vars: &[(&str, VariableId)],
    ) -> BTreeMap<String, Out> {
        let args = vars.iter().map(|(key, id)| (*key, self.get(*id))).collect();
        self.call("org.cell.polynomial", function, args)
    }
    pub fn text_literal(&mut self, target: BindingId, text: &str) {
        let value = self.string(text);
        self.text(target, value);
    }
    pub fn sync(&mut self, target: BindingId, variable: VariableId) {
        let value = self.get(variable);
        self.value(target, value);
    }
    pub fn equal_int(&mut self, variable: VariableId, value: i64) -> Out {
        let a = self.get(variable);
        let b = self.int(value);
        self.compare(CompareMode::Equal, a, b)
    }
    pub fn not(&mut self, value: Out) -> Out {
        let n = self.add(NodeTemplate::Not, NodeProperty::None, "反转开关");
        self.wire(value, n, "value");
        Out(n, "out".into())
    }
    pub fn command(&mut self, name: &str) -> (ExportId, NodeId) {
        let graph = SystemIdGenerator.generate();
        let id = SystemIdGenerator.generate();
        self.definition.interfaces.push(InterfaceDeclaration {
            id,
            name: name.into(),
            kind: InterfaceKind::Command,
            purity: FunctionPurity::Impure,
            visibility: InterfaceVisibility::Private,
            inputs: vec![],
            outputs: vec![],
            graph: Some(graph),
            variable: None,
            event: None,
        });
        self.definition.graphs.push(GraphDefinition {
            id: graph,
            name: name.into(),
            locals: vec![],
            data: Default::default(),
        });
        self.graph = graph;
        self.section = 0.;
        self.count = 0;
        let entry = self.add(NodeTemplate::BeginPlay, NodeProperty::None, name);
        let ret = self.add(
            NodeTemplate::Return,
            NodeProperty::Export(Some(id)),
            "结束一次完整更新",
        );
        self.flow = Some(Out(entry, "then".into()));
        (id, ret)
    }
    pub fn invoke(&mut self, export: ExportId) {
        let node = self.add(
            NodeTemplate::CallFunction,
            NodeProperty::Export(Some(export)),
            "复用完整刷新命令",
        );
        self.effect(node);
    }
    pub fn return_to(&mut self, node: NodeId) {
        if let Some(flow) = self.flow.take() {
            self.wire(flow, node, "exec");
        }
    }
    pub fn finish(
        mut self,
    ) -> (
        BlueprintDefinition,
        BehaviorSlot<cell_project::ProjectDomainAssetReference, cell_ui::UiBehaviorTarget>,
    ) {
        use blueprint_editor::behavior::BehaviorHost;
        let specs = blueprint_editor::StandaloneBehaviorHost.host_operation_specs();
        let signatures = blueprint_editor::program_compiler::host_signatures_for_definition(
            &self.definition,
            &specs,
        )
        .unwrap();
        for gi in 0..self.definition.graphs.len() {
            for ni in 0..self.definition.graphs[gi].data.nodes.len() {
                let mut n = self.definition.graphs[gi].data.nodes[ni].clone();
                if n.template.has_dynamic_signature() || n.template == NodeTemplate::Convert {
                    n.dynamic_pins = node_signature(
                        &self.definition,
                        self.definition.graphs[gi].id,
                        &n,
                        &signatures,
                    )
                    .unwrap();
                    let ns = NamespacedIdGenerator::new(*n.id.as_raw());
                    n.pins = n
                        .dynamic_pins
                        .iter()
                        .map(|p| ns.derive(format!("pin/{}", p.id)))
                        .collect();
                }
                let position = self.definition.graphs[gi].data.presentation.nodes[&n.id].position;
                self.definition.graphs[gi]
                    .data
                    .presentation
                    .nodes
                    .insert(n.id, NodePresentation::for_node(&n, position));
                self.definition.graphs[gi].data.nodes[ni] = n;
            }
        }
        for (graph, from, to, key) in self.wires {
            let data = &mut self
                .definition
                .graphs
                .iter_mut()
                .find(|g| g.id == graph)
                .unwrap()
                .data;
            let pin = |id, key: &str| {
                let n = data.nodes.iter().find(|n| n.id == id).unwrap();
                n.pins[(0..n.pin_count())
                    .find(|i| n.pin(*i).unwrap().id == key)
                    .unwrap_or_else(|| panic!("missing pin {key} on {:?} {}", n.template, n.title))]
            };
            data.connections.push(ConnectionData {
                from_node: from.0,
                from_pin: pin(from.0, &from.1),
                to_node: to,
                to_pin: pin(to, &key),
            });
        }
        for graph in &mut self.definition.graphs {
            let max_x = graph
                .data
                .presentation
                .nodes
                .values()
                .map(|p| p.position[0])
                .fold(0f32, f32::max);
            let max_y = graph
                .data
                .presentation
                .nodes
                .values()
                .map(|p| p.position[1])
                .fold(0f32, f32::max);
            for node in graph
                .data
                .nodes
                .iter()
                .filter(|n| n.template == NodeTemplate::Return)
            {
                graph
                    .data
                    .presentation
                    .nodes
                    .get_mut(&node.id)
                    .unwrap()
                    .position = [max_x + 360., max_y];
            }
            let entries: Vec<_> = graph
                .data
                .nodes
                .iter()
                .filter(|n| n.template == NodeTemplate::BeginPlay)
                .map(|n| {
                    (
                        n.title.clone(),
                        graph.data.presentation.nodes[&n.id].position[1],
                    )
                })
                .collect();
            let sections = if entries.len() > 1 {
                entries
            } else {
                vec![(graph.name.clone(), 0.)]
            };
            for (index, (title, start)) in sections.iter().enumerate() {
                let end = sections.get(index + 1).map(|p| p.1).unwrap_or(f32::MAX);
                let members: Vec<_> = graph
                    .data
                    .nodes
                    .iter()
                    .filter(|n| {
                        let y = graph.data.presentation.nodes[&n.id].position[1];
                        y >= *start && y < end
                    })
                    .map(|n| n.id)
                    .collect();
                if members.is_empty() {
                    continue;
                }
                let bottom = members
                    .iter()
                    .map(|id| {
                        let p = &graph.data.presentation.nodes[id];
                        p.position[1] + p.size[1]
                    })
                    .fold(*start, f32::max);
                let id = SystemIdGenerator.generate();
                graph.data.presentation.comments.insert(
                    id,
                    CommentBox {
                        id,
                        title: title.clone(),
                        position: [-40., *start - 60.],
                        size: [max_x + 760., bottom - *start + 140.],
                        color: [0.13, 0.27, 0.42, 0.3],
                        members,
                    },
                );
            }
        }
        for graph in &self.definition.graphs {
            for node in &graph.data.nodes {
                node.validate().unwrap_or_else(|e| {
                    panic!(
                        "invalid recipe node {} {:?}: {e:?}",
                        node.title, node.template
                    )
                });
            }
        }
        self.definition.validate(Default::default()).unwrap();
        (self.definition, self.slot)
    }
}
