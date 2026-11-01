use std::collections::BTreeMap;

use cell_id::CellId;
use cell_semantics::{
    ActionRisk, ActionStatus, SemanticActionDescriptor, SemanticActionRequest,
    SemanticActionResult, SemanticDiagnostic, SemanticDiff, SemanticName, SemanticNode,
    SemanticOrigin, SemanticParameter, SemanticProperty, SemanticProvider, SemanticProviderError,
    SemanticQuery, SemanticRef, SemanticRelation, SemanticSeverity, SemanticSnapshot,
    SemanticState, SemanticValue, SemanticValueKind, SemanticValueSchema,
};

use crate::{
    BlueprintEditor, BlueprintNode, NodeCategory, NodeId, NodeProperty, NodeTemplate, PinDirection,
    PinType,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NodeIntent {
    Trigger,
    Decide,
    Provide,
    Transform,
    Wait,
    Communicate,
}

impl NodeIntent {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Trigger => "当……发生",
            Self::Decide => "判断",
            Self::Provide => "获取或提供",
            Self::Transform => "计算或转换",
            Self::Wait => "等待",
            Self::Communicate => "显示或通知",
        }
    }

    fn semantic_name(self) -> SemanticName {
        semantic_name(match self {
            Self::Trigger => "blueprint.intent.trigger",
            Self::Decide => "blueprint.intent.decide",
            Self::Provide => "blueprint.intent.provide",
            Self::Transform => "blueprint.intent.transform",
            Self::Wait => "blueprint.intent.wait",
            Self::Communicate => "blueprint.intent.communicate",
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlueprintPortDefinition {
    pub key: String,
    pub label: String,
    pub data_type: PinType,
    pub direction: PinDirection,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlueprintNodeDefinition {
    pub template: NodeTemplate,
    pub kind: SemanticName,
    pub intent: NodeIntent,
    pub category: NodeCategory,
    pub label: String,
    pub description: String,
    pub aliases: Vec<String>,
    pub ports: Vec<BlueprintPortDefinition>,
}

/// Deterministic semantic catalog for every Blueprint node currently exposed
/// by the visual editor.
#[derive(Clone, Debug)]
pub struct BlueprintNodeRegistry {
    definitions: Vec<BlueprintNodeDefinition>,
}

pub struct BlueprintEditSession {
    document: CellId,
    graph: crate::GraphTarget,
    revision: u64,
    editor: BlueprintEditor,
    registry: BlueprintNodeRegistry,
}

impl BlueprintEditSession {
    pub fn new_for_graph(
        document: CellId,
        graph: crate::GraphTarget,
        revision: u64,
        editor: BlueprintEditor,
    ) -> Self {
        Self {
            document,
            graph,
            revision,
            editor,
            registry: BlueprintNodeRegistry::new(),
        }
    }

    pub const fn revision(&self) -> u64 {
        self.revision
    }

    pub fn editor(&self) -> &BlueprintEditor {
        &self.editor
    }

    pub fn into_editor(self) -> BlueprintEditor {
        self.editor
    }

    fn adapter(&self) -> BlueprintSemanticAdapter<'_> {
        BlueprintSemanticAdapter::new_for_graph(
            self.document,
            self.graph,
            self.revision,
            &self.editor,
            &self.registry,
        )
    }
}

impl BlueprintEditSession {
    /// Pure caller-supplied identity data; publishing still requires Project Command.
    pub fn apply_action_with_context(
        &mut self,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
    ) -> Result<SemanticActionResult, SemanticProviderError> {
        self.apply_with_context(request, Some(context))
    }
    fn apply_with_context(
        &mut self,
        request: &SemanticActionRequest,
        context: Option<&cell_project::ProjectDomainPrepareContext>,
    ) -> Result<SemanticActionResult, SemanticProviderError> {
        let validation = self.validate_action(request)?;
        if validation.status != ActionStatus::Validated || request.dry_run {
            return Ok(validation);
        }
        let next_revision = self
            .revision
            .checked_add(1)
            .ok_or_else(|| SemanticProviderError::Provider("revision overflow".into()))?;
        let before = self.adapter().complete_snapshot();
        if let Some(context) = context {
            crate::project_adapter::apply_semantic_request_for_graph_with_context(
                &mut self.editor,
                &self.registry,
                self.document,
                self.graph,
                request,
                context,
            )
        } else {
            crate::project_adapter::apply_semantic_request_for_graph(
                &mut self.editor,
                &self.registry,
                self.document,
                self.graph,
                request,
            )
        }
        .map_err(|error| SemanticProviderError::Provider(error.to_string()))?;
        self.revision = next_revision;
        let after = self.adapter().complete_snapshot();
        Ok(SemanticActionResult {
            request_id: request.request_id,
            status: ActionStatus::Applied,
            revision: Some(self.revision),
            diff: cell_semantics::diff_complete_snapshots(&before, &after)?,
            diagnostics: Vec::new(),
        })
    }
}

impl SemanticProvider for BlueprintEditSession {
    fn domain(&self) -> SemanticName {
        self.adapter().domain()
    }

    fn snapshot(&self, query: &SemanticQuery) -> Result<SemanticSnapshot, SemanticProviderError> {
        self.adapter().snapshot(query)
    }

    fn validate_action(
        &self,
        request: &SemanticActionRequest,
    ) -> Result<SemanticActionResult, SemanticProviderError> {
        self.adapter().validate_action(request)
    }

    fn apply_action(
        &mut self,
        request: &SemanticActionRequest,
    ) -> Result<SemanticActionResult, SemanticProviderError> {
        self.apply_with_context(request, None)
    }
}

impl Default for BlueprintNodeRegistry {
    fn default() -> Self {
        let definitions = NodeTemplate::ALL.into_iter().map(node_definition).collect();
        Self { definitions }
    }
}

impl BlueprintNodeRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn definitions(&self) -> &[BlueprintNodeDefinition] {
        &self.definitions
    }

    pub fn definition(&self, template: NodeTemplate) -> &BlueprintNodeDefinition {
        self.definitions
            .iter()
            .find(|definition| definition.template == template)
            .expect("every NodeTemplate must have one semantic definition")
    }

    pub fn find_kind(&self, kind: &SemanticName) -> Option<&BlueprintNodeDefinition> {
        self.definitions
            .iter()
            .find(|definition| &definition.kind == kind)
    }
}

fn node_definition(template: NodeTemplate) -> BlueprintNodeDefinition {
    let (kind, intent, aliases): (&str, NodeIntent, &[&str]) = match template {
        NodeTemplate::BeginPlay => (
            "blueprint.event.begin_play",
            NodeIntent::Trigger,
            &["开始", "程序启动"],
        ),
        NodeTemplate::FunctionEntry => ("blueprint.function.entry", NodeIntent::Trigger, &[]),
        NodeTemplate::LibraryCall => ("blueprint.library.call", NodeIntent::Transform, &[]),
        NodeTemplate::Branch => (
            "blueprint.flow.branch",
            NodeIntent::Decide,
            &["如果", "判断", "二选一"],
        ),
        NodeTemplate::Boolean => (
            "blueprint.data.boolean",
            NodeIntent::Provide,
            &["真假", "开关"],
        ),
        NodeTemplate::Integer => (
            "blueprint.data.integer",
            NodeIntent::Provide,
            &["整数", "计数"],
        ),
        NodeTemplate::Float => (
            "blueprint.data.float",
            NodeIntent::Provide,
            &["小数", "数值"],
        ),
        NodeTemplate::String => (
            "blueprint.data.string",
            NodeIntent::Provide,
            &["字符串", "字符"],
        ),
        NodeTemplate::Text => (
            "blueprint.data.text",
            NodeIntent::Provide,
            &["文字", "本地化文本"],
        ),
        NodeTemplate::Name => (
            "blueprint.data.name",
            NodeIntent::Provide,
            &["名称", "标识"],
        ),
        NodeTemplate::Color => (
            "blueprint.data.color",
            NodeIntent::Provide,
            &["颜色", "RGBA"],
        ),
        NodeTemplate::Vector => (
            "blueprint.data.vector",
            NodeIntent::Provide,
            &["坐标", "方向"],
        ),
        NodeTemplate::Object => (
            "blueprint.data.object",
            NodeIntent::Provide,
            &["对象", "引用"],
        ),
        NodeTemplate::Add => (
            "blueprint.math.add",
            NodeIntent::Transform,
            &["相加", "求和"],
        ),
        NodeTemplate::Multiply => (
            "blueprint.math.multiply",
            NodeIntent::Transform,
            &["相乘", "乘法"],
        ),
        NodeTemplate::PrintString => (
            "blueprint.output.print_string",
            NodeIntent::Communicate,
            &["显示文字", "输出日志", "通知"],
        ),
        NodeTemplate::Delay => (
            "blueprint.flow.delay",
            NodeIntent::Wait,
            &["等待", "稍后继续"],
        ),
        NodeTemplate::FormatText => (
            "blueprint.text.format",
            NodeIntent::Transform,
            &["格式化文字", "填入文本"],
        ),
        NodeTemplate::Append => (
            "blueprint.text.append",
            NodeIntent::Transform,
            &["拼接", "连接文字"],
        ),
        NodeTemplate::ArrayMake => (
            "blueprint.collection.array_make",
            NodeIntent::Transform,
            &[],
        ),
        NodeTemplate::ArrayGet => ("blueprint.collection.array_get", NodeIntent::Transform, &[]),
        NodeTemplate::ArraySet => ("blueprint.collection.array_set", NodeIntent::Transform, &[]),
        NodeTemplate::StructMake => (
            "blueprint.collection.struct_make",
            NodeIntent::Transform,
            &[],
        ),
        NodeTemplate::StructGet => (
            "blueprint.collection.struct_get",
            NodeIntent::Transform,
            &[],
        ),
        NodeTemplate::StructSet => (
            "blueprint.collection.struct_set",
            NodeIntent::Transform,
            &[],
        ),
        NodeTemplate::EnumConst => (
            "blueprint.collection.enum_const",
            NodeIntent::Transform,
            &[],
        ),
        NodeTemplate::EnumIs => ("blueprint.collection.enum_is", NodeIntent::Transform, &[]),
        NodeTemplate::ForEach => ("blueprint.collection.for_each", NodeIntent::Transform, &[]),
        NodeTemplate::GetLocal => ("blueprint.program.get_local", NodeIntent::Provide, &[]),
        NodeTemplate::SetLocal => ("blueprint.program.set_local", NodeIntent::Transform, &[]),
        NodeTemplate::GetVariable => ("blueprint.program.get_variable", NodeIntent::Provide, &[]),
        NodeTemplate::SetVariable => ("blueprint.program.set_variable", NodeIntent::Transform, &[]),
        NodeTemplate::SelfValue => ("blueprint.program.self_value", NodeIntent::Provide, &[]),
        NodeTemplate::OwnerValue => ("blueprint.program.owner_value", NodeIntent::Provide, &[]),
        NodeTemplate::EventParameter => (
            "blueprint.program.event_parameter",
            NodeIntent::Provide,
            &[],
        ),
        NodeTemplate::Convert => ("blueprint.program.convert", NodeIntent::Transform, &[]),
        NodeTemplate::Compare => ("blueprint.program.compare", NodeIntent::Transform, &[]),
        NodeTemplate::Subtract => ("blueprint.program.subtract", NodeIntent::Transform, &[]),
        NodeTemplate::Divide => ("blueprint.program.divide", NodeIntent::Transform, &[]),
        NodeTemplate::Not => ("blueprint.program.not", NodeIntent::Transform, &[]),
        NodeTemplate::EmitEvent => ("blueprint.program.emit_event", NodeIntent::Transform, &[]),
        NodeTemplate::WaitEvent => ("blueprint.program.wait_event", NodeIntent::Wait, &[]),
        NodeTemplate::Yield => ("blueprint.program.yield", NodeIntent::Wait, &[]),
        NodeTemplate::GetBinding => ("blueprint.program.get_binding", NodeIntent::Provide, &[]),
        NodeTemplate::HostQuery => ("blueprint.program.host_query", NodeIntent::Transform, &[]),
        NodeTemplate::HostCommand => ("blueprint.program.host_command", NodeIntent::Transform, &[]),
        NodeTemplate::HostTask => ("blueprint.program.host_task", NodeIntent::Wait, &[]),
        NodeTemplate::CallFunction => (
            "blueprint.program.call_function",
            NodeIntent::Transform,
            &[],
        ),
        NodeTemplate::CallTask => ("blueprint.program.call_task", NodeIntent::Wait, &[]),
        NodeTemplate::Return => ("blueprint.program.return", NodeIntent::Transform, &[]),
        NodeTemplate::PublicCall => ("blueprint.public.call", NodeIntent::Transform, &[]),
        NodeTemplate::GetPublicProperty => {
            ("blueprint.public.get_property", NodeIntent::Transform, &[])
        }
        NodeTemplate::SetPublicProperty => {
            ("blueprint.public.set_property", NodeIntent::Transform, &[])
        }
        NodeTemplate::SubscribePublicSignal => {
            ("blueprint.public.subscribe", NodeIntent::Transform, &[])
        }
    };
    BlueprintNodeDefinition {
        template,
        kind: semantic_name(kind),
        intent,
        category: template.category(),
        label: template.title().to_owned(),
        description: template.description().to_owned(),
        aliases: aliases.iter().map(|alias| (*alias).to_owned()).collect(),
        ports: template
            .pins()
            .iter()
            .map(|port| BlueprintPortDefinition {
                key: port.id.to_string(),
                label: port.label.to_string(),
                data_type: port.data_type,
                direction: port.direction,
            })
            .collect(),
    }
}

/// Read-only semantic projection of the current visual Blueprint graph.
///
/// Mutating action descriptors are deliberately discoverable, but
/// `apply_action` stays disabled until editor revisions and document
/// transactions own the commit boundary.
pub struct BlueprintSemanticAdapter<'a> {
    document: CellId,
    graph: crate::GraphTarget,
    revision: u64,
    editor: &'a BlueprintEditor,
    registry: &'a BlueprintNodeRegistry,
}

impl<'a> BlueprintSemanticAdapter<'a> {
    /// Canonical read-only value projection used by complete semantic diffs.
    /// This maps a typed property only; it grants no author lease or edit authority.
    pub fn property_semantic_value(property: &NodeProperty) -> SemanticValue {
        node_property_value(property)
    }

    pub fn new_for_graph(
        document: CellId,
        graph: crate::GraphTarget,
        revision: u64,
        editor: &'a BlueprintEditor,
        registry: &'a BlueprintNodeRegistry,
    ) -> Self {
        Self {
            document,
            graph,
            revision,
            editor,
            registry,
        }
    }

    pub fn graph_ref(&self) -> SemanticRef {
        crate::graph_semantic_ref(self.document, self.graph)
    }

    fn all_nodes(&self) -> Vec<SemanticNode> {
        let graph_ref = self.graph_ref();
        let mut nodes = vec![self.graph_node(graph_ref.clone())];
        for node in &self.editor.nodes {
            let node_ref = crate::node_semantic_ref(self.document, self.graph, node.id);
            nodes.push(self.node_snapshot(node, graph_ref.clone(), node_ref.clone()));
            for (index, port) in node.pins().into_iter().enumerate() {
                nodes.push(self.port_snapshot(node, index, port, node_ref.clone()));
            }
        }
        nodes
    }

    /// Internal transaction projection: never route authoritative diffs through query pagination.
    pub(crate) fn complete_snapshot(&self) -> SemanticSnapshot {
        let mut snapshot = SemanticSnapshot::new(self.domain(), self.revision);
        snapshot.nodes = self.all_nodes();
        snapshot.canonicalize();
        snapshot
    }

    /// The complete semantic footprint of one node when its pin inventory and
    /// graph connections are unchanged. This is enough for ordinary property
    /// edits; structural Format Text edits still use the full graph snapshot.
    pub(crate) fn node_family_snapshot(&self, id: NodeId) -> Option<SemanticSnapshot> {
        let node = self.editor.node(id)?;
        let reference = crate::node_semantic_ref(self.document, self.graph, id);
        let mut snapshot = SemanticSnapshot::new(self.domain(), self.revision);
        snapshot
            .nodes
            .push(self.node_snapshot(node, self.graph_ref(), reference.clone()));
        for (index, port) in node.pins().into_iter().enumerate() {
            snapshot
                .nodes
                .push(self.port_snapshot(node, index, port, reference.clone()));
        }
        snapshot.canonicalize();
        Some(snapshot)
    }

    fn graph_node(&self, reference: SemanticRef) -> SemanticNode {
        SemanticNode {
            reference,
            kind: semantic_name("blueprint.graph.main"),
            label: "主蓝图".into(),
            description: Some("当前可视图的语义快照".into()),
            state: SemanticState {
                enabled: true,
                ..SemanticState::default()
            },
            properties: BTreeMap::from([
                property(
                    "blueprint.node_count",
                    self.editor.nodes.len() as i64,
                    false,
                ),
                property(
                    "blueprint.connection_count",
                    self.editor.connections.len() as i64,
                    false,
                ),
            ]),
            relations: Vec::new(),
            affordances: vec![
                organization_action(),
                extract_function_action(),
                create_node_action(),
                move_nodes_action(),
                delete_nodes_action(),
                duplicate_nodes_action(),
                paste_fragment_action(),
            ],
            origin: Some(SemanticOrigin {
                source_kind: semantic_name("editor.blueprint_graph"),
                document: Some(self.document),
                path: Some(self.graph.graph_path()),
                span: None,
            }),
        }
    }

    fn node_snapshot(
        &self,
        node: &BlueprintNode,
        graph_ref: SemanticRef,
        reference: SemanticRef,
    ) -> SemanticNode {
        let definition = self.registry.definition(node.template);
        let mut properties = BTreeMap::from([
            property("blueprint.title", node.title.clone(), true),
            property("blueprint.position_x", f64::from(node.position.x), true),
            property("blueprint.position_y", f64::from(node.position.y), true),
            property("blueprint.width", f64::from(node.size.x), false),
            property("blueprint.height", f64::from(node.size.y), false),
            property("blueprint.enabled", node.enabled, true),
            property(
                "blueprint.intent",
                definition.intent.semantic_name().to_string(),
                false,
            ),
            property(
                "blueprint.category",
                definition.category.label().to_owned(),
                false,
            ),
        ]);
        if node.template == NodeTemplate::FormatText {
            properties.insert(
                semantic_name("blueprint.arguments"),
                SemanticProperty {
                    value: SemanticValue::Integer(node.format_text_arguments as i64),
                    mutable: true,
                    sensitive: false,
                },
            );
        }
        if matches!(&node.property, NodeProperty::PrintString(_)) {
            let SemanticValue::Object(values) = node_property_value(&node.property) else {
                unreachable!()
            };
            for (key, value) in values {
                properties.insert(
                    key,
                    SemanticProperty {
                        value,
                        mutable: true,
                        sensitive: false,
                    },
                );
            }
        }
        properties.insert(
            semantic_name("blueprint.value"),
            SemanticProperty {
                value: node_property_value(&node.property),
                mutable: !matches!(node.property, NodeProperty::None)
                    && !node.template.requires_definition_context(),
                sensitive: false,
            },
        );
        properties.insert(
            semantic_name("blueprint.requires_definition_context"),
            SemanticProperty {
                value: SemanticValue::Bool(node.template.requires_definition_context()),
                mutable: false,
                sensitive: false,
            },
        );
        {
            let crate::GraphTarget::Definition { definition, .. } = self.graph;
            let kinds: Vec<&str> = match node.property {
                NodeProperty::Local(_) => vec!["blueprint.local"],
                NodeProperty::Variable(_) => vec!["blueprint.variable"],
                NodeProperty::Binding(_) => vec!["blueprint.binding"],
                NodeProperty::Event(_) => vec!["blueprint.event"],
                NodeProperty::Export(_) => vec!["blueprint.interface"],
                NodeProperty::Parameter(_) => vec!["blueprint.interface_port"],
                NodeProperty::PublicInterface(_) => vec!["blueprint.import"],
                _ => Vec::new(),
            };
            if !kinds.is_empty() {
                let mut schema = BTreeMap::from([
                    (
                        semantic_name("blueprint.declaration_scope"),
                        SemanticValue::Reference(Box::new(crate::behavior::definition_ref(
                            self.document,
                            definition,
                        ))),
                    ),
                    (
                        semantic_name("blueprint.allowed_kinds"),
                        SemanticValue::List(
                            kinds
                                .into_iter()
                                .map(|k| SemanticValue::Text(k.into()))
                                .collect(),
                        ),
                    ),
                    (
                        semantic_name("blueprint.allow_clear"),
                        SemanticValue::Bool(true),
                    ),
                ]);
                if matches!(
                    node.template,
                    NodeTemplate::EventParameter | NodeTemplate::Return
                ) {
                    schema.insert(
                        semantic_name("blueprint.entry_graph"),
                        SemanticValue::Reference(Box::new(graph_ref.clone())),
                    );
                }
                if matches!(
                    node.template,
                    NodeTemplate::CallFunction | NodeTemplate::CallTask
                ) {
                    schema.insert(
                        semantic_name("blueprint.interface_kinds"),
                        SemanticValue::List(if node.template == NodeTemplate::CallTask {
                            vec![SemanticValue::Text("task".into())]
                        } else {
                            vec![
                                SemanticValue::Text("function".into()),
                                SemanticValue::Text("command".into()),
                            ]
                        }),
                    );
                }
                properties.insert(
                    semantic_name("blueprint.symbol_schema"),
                    SemanticProperty {
                        value: SemanticValue::Object(schema),
                        mutable: false,
                        sensitive: false,
                    },
                );
            }
        }
        {
            let crate::GraphTarget::Definition { definition, .. } = self.graph;
            let symbol = match node.property {
                NodeProperty::PublicInterface(ref p) if p.import.is_some() => {
                    Some(crate::behavior::member_ref(
                        self.document,
                        definition,
                        "imports",
                        p.import.unwrap(),
                    ))
                }
                NodeProperty::Local(Some(id)) => match self.graph {
                    crate::GraphTarget::Definition { graph, .. } => Some(
                        crate::local_authoring::local_ref(self.document, definition, graph, id),
                    ),
                },
                NodeProperty::Variable(Some(id)) => Some(crate::behavior::member_ref(
                    self.document,
                    definition,
                    "variables",
                    id,
                )),
                NodeProperty::Event(Some(id)) => Some(crate::behavior::member_ref(
                    self.document,
                    definition,
                    "events",
                    id,
                )),
                NodeProperty::Binding(Some(id)) => Some(crate::behavior::member_ref(
                    self.document,
                    definition,
                    "bindings",
                    id,
                )),
                NodeProperty::Export(Some(id)) => Some(crate::behavior::member_ref(
                    self.document,
                    definition,
                    "interfaces",
                    id,
                )),
                _ => None,
            };
            if let Some(symbol) = symbol {
                properties.insert(
                    semantic_name("blueprint.symbol"),
                    SemanticProperty {
                        value: SemanticValue::Reference(Box::new(symbol)),
                        mutable: true,
                        sensitive: false,
                    },
                );
            }
        }
        if let (
            crate::GraphTarget::Definition { definition, .. },
            NodeProperty::PublicInterface(p),
        ) = (self.graph, &node.property)
        {
            let kinds = match node.template {
                NodeTemplate::PublicCall => vec!["command", "function"],
                NodeTemplate::GetPublicProperty | NodeTemplate::SetPublicProperty => {
                    vec!["property"]
                }
                NodeTemplate::SubscribePublicSignal => vec!["event"],
                _ => vec![],
            };
            properties.insert(
                semantic_name("blueprint.public_interface_kinds"),
                SemanticProperty {
                    value: SemanticValue::List(
                        kinds
                            .into_iter()
                            .map(|k| SemanticValue::Text(k.into()))
                            .collect(),
                    ),
                    mutable: false,
                    sensitive: false,
                },
            );
            if node.template == NodeTemplate::SubscribePublicSignal {
                properties.insert(
                    semantic_name("blueprint.receiver_event"),
                    SemanticProperty {
                        value: p
                            .event
                            .map(|id| {
                                SemanticValue::Reference(Box::new(crate::behavior::member_ref(
                                    self.document,
                                    definition,
                                    "events",
                                    id,
                                )))
                            })
                            .unwrap_or(SemanticValue::Null),
                        mutable: true,
                        sensitive: false,
                    },
                );
                properties.insert(
                    semantic_name("blueprint.receiver_event_schema"),
                    SemanticProperty {
                        value: SemanticValue::Object(BTreeMap::from([
                            (
                                semantic_name("blueprint.declaration_scope"),
                                SemanticValue::Reference(Box::new(
                                    crate::behavior::definition_ref(self.document, definition),
                                )),
                            ),
                            (
                                semantic_name("blueprint.required_kind"),
                                SemanticValue::Text("blueprint.event".into()),
                            ),
                            (
                                semantic_name("blueprint.signature_from"),
                                p.import
                                    .map(|id| {
                                        SemanticValue::Reference(Box::new(
                                            crate::behavior::member_ref(
                                                self.document,
                                                definition,
                                                "imports",
                                                id,
                                            ),
                                        ))
                                    })
                                    .unwrap_or(SemanticValue::Null),
                            ),
                            (
                                semantic_name("blueprint.allow_clear"),
                                SemanticValue::Bool(true),
                            ),
                            (
                                semantic_name("blueprint.signature_rule"),
                                SemanticValue::Text(
                                    "exact input names/types/arity; receiver PortIds remain local"
                                        .into(),
                                ),
                            ),
                        ])),
                        mutable: false,
                        sensitive: false,
                    },
                );
            }
        }
        if matches!(node.property, NodeProperty::HostCall(_)) {
            properties.insert(
                semantic_name("blueprint.host_signature_schema"),
                SemanticProperty {
                    value: SemanticValue::Object(BTreeMap::from([
                        (
                            semantic_name("blueprint.catalog_owner"),
                            SemanticValue::Reference(Box::new(
                                crate::behavior::behavior_owner_ref(self.document),
                            )),
                        ),
                        (
                            semantic_name("blueprint.catalog_property"),
                            SemanticValue::Text("behavior.host_operations".into()),
                        ),
                        (
                            semantic_name("blueprint.host_kind"),
                            SemanticValue::Text(
                                match node.template {
                                    NodeTemplate::HostQuery => "query",
                                    NodeTemplate::HostCommand => "command",
                                    _ => "task",
                                }
                                .into(),
                            ),
                        ),
                    ])),
                    mutable: false,
                    sensitive: false,
                },
            );
        }
        if matches!(node.property, NodeProperty::Type(_)) {
            properties.insert(
                semantic_name("blueprint.conversion_choices"),
                SemanticProperty {
                    value: SemanticValue::List(
                        [
                            PinType::Boolean,
                            PinType::Integer,
                            PinType::Number,
                            PinType::String,
                            PinType::Text,
                            PinType::Name,
                            PinType::Color,
                            PinType::Vector,
                            PinType::Object,
                            PinType::Any,
                        ]
                        .into_iter()
                        .map(|ty| SemanticValue::Text(crate::behavior::data_type_name(ty).into()))
                        .collect(),
                    ),
                    mutable: false,
                    sensitive: false,
                },
            );
        }
        if matches!(node.property, NodeProperty::Comparison(_)) {
            properties.insert(
                semantic_name("blueprint.comparison_choices"),
                SemanticProperty {
                    value: SemanticValue::List(
                        [
                            "equal",
                            "not_equal",
                            "less",
                            "less_equal",
                            "greater",
                            "greater_equal",
                        ]
                        .into_iter()
                        .map(|mode| SemanticValue::Text(mode.into()))
                        .collect(),
                    ),
                    mutable: false,
                    sensitive: false,
                },
            );
        }
        if let NodeProperty::HostCall(call) = &node.property
            && let Some(operation) = call.operation
        {
            properties.insert(
                semantic_name("blueprint.host_signature"),
                SemanticProperty {
                    value: SemanticValue::Object(BTreeMap::from([
                        (
                            semantic_name("blueprint.host_operation"),
                            SemanticValue::Text(operation.identifier().into()),
                        ),
                        (
                            semantic_name("blueprint.host_version"),
                            SemanticValue::Integer(call.version as i64),
                        ),
                    ])),
                    mutable: true,
                    sensitive: false,
                },
            );
        }
        if let NodeProperty::Type(ty) = node.property {
            properties.insert(
                semantic_name("blueprint.conversion_type"),
                SemanticProperty {
                    value: SemanticValue::Text(crate::behavior::data_type_name(ty).into()),
                    mutable: true,
                    sensitive: false,
                },
            );
        }
        if let NodeProperty::Comparison(mode) = node.property {
            properties.insert(
                semantic_name("blueprint.comparison"),
                SemanticProperty {
                    value: SemanticValue::Text(
                        serde_json::to_value(mode).unwrap().as_str().unwrap().into(),
                    ),
                    mutable: true,
                    sensitive: false,
                },
            );
        }
        if let NodeProperty::LibraryCall(call) = &node.property {
            properties.insert(
                semantic_name("blueprint.library_error_mode"),
                property(
                    "blueprint.library_error_mode",
                    crate::library_error_authoring::error_mode_name(call.error_mode).to_owned(),
                    true,
                )
                .1,
            );
        }
        SemanticNode {
            reference: reference.clone(),
            kind: definition.kind.clone(),
            label: node.title.clone(),
            description: Some(definition.description.clone()),
            state: SemanticState {
                enabled: node.enabled,
                selected: self.editor.selected_node == Some(node.id),
                ..SemanticState::default()
            },
            properties,
            relations: vec![SemanticRelation {
                kind: semantic_name("semantic.contained_by"),
                source: reference,
                target: graph_ref,
                label: None,
            }],
            affordances: {
                let mut actions = vec![
                    explain_node_action(),
                    move_node_action(),
                    clone_node_action(),
                    set_property_action(),
                    delete_node_action(),
                ];
                if node.template == NodeTemplate::LibraryCall {
                    actions.push(rebind_library_call_action());
                    actions.push(library_error_mode_action());
                }
                actions
            },
            origin: Some(SemanticOrigin {
                source_kind: semantic_name("editor.blueprint_node"),
                document: Some(self.document),
                path: Some(self.graph.node_path(node.id)),
                span: None,
            }),
        }
    }

    fn port_snapshot(
        &self,
        node: &BlueprintNode,
        index: usize,
        port: crate::PinDefinition,
        parent: SemanticRef,
    ) -> SemanticNode {
        let reference = crate::pin_semantic_ref(
            self.document,
            self.graph,
            node.id,
            node.pin_id(index).expect("validated persistent pin"),
        );
        let mut relations = vec![SemanticRelation {
            kind: semantic_name("semantic.contained_by"),
            source: reference.clone(),
            target: parent,
            label: None,
        }];
        for connection in
            self.editor.connections.iter().filter(|connection| {
                connection.from_node == node.id && connection.from_pin == index
            })
        {
            let target_node = self
                .editor
                .node(connection.to_node)
                .expect("editor connections always reference existing nodes");
            let target_port = target_node
                .pin_id(connection.to_pin)
                .expect("editor connections always reference existing pins");
            relations.push(connected_pin_relation(
                self.document,
                self.graph,
                &reference,
                connection.to_node,
                target_port,
            ));
        }
        SemanticNode {
            reference,
            kind: pin_kind(port.data_type),
            label: if port.label.is_empty() {
                port.id.to_string()
            } else {
                port.label.to_string()
            },
            description: Some(format!(
                "{} {} Pin",
                port.data_type.label(),
                match port.direction {
                    PinDirection::Input => "输入",
                    PinDirection::Output => "输出",
                }
            )),
            state: SemanticState {
                enabled: node.enabled,
                ..SemanticState::default()
            },
            properties: BTreeMap::from([
                property("blueprint.port_key", port.id.to_string(), false),
                property(
                    "blueprint.port_direction",
                    match port.direction {
                        PinDirection::Input => "input",
                        PinDirection::Output => "output",
                    },
                    false,
                ),
                property(
                    "blueprint.port_type",
                    port.data_type.label().to_owned(),
                    false,
                ),
            ]),
            relations,
            affordances: if port.direction == PinDirection::Output {
                vec![connect_port_action(), disconnect_port_action()]
            } else {
                vec![disconnect_port_action()]
            },
            origin: Some(SemanticOrigin {
                source_kind: semantic_name("editor.blueprint_pin"),
                document: Some(self.document),
                path: Some(self.graph.pin_path(
                    node.id,
                    node.pin_id(index).expect("validated persistent pin"),
                )),
                span: None,
            }),
        }
    }

    fn target_exists(&self, target: &SemanticRef) -> bool {
        self.all_nodes()
            .iter()
            .any(|node| &node.reference == target)
    }

    fn target_affordances(&self, target: &SemanticRef) -> Vec<SemanticActionDescriptor> {
        self.all_nodes()
            .into_iter()
            .find(|node| &node.reference == target)
            .map(|node| node.affordances)
            .unwrap_or_default()
    }

    fn result(
        &self,
        request: &SemanticActionRequest,
        status: ActionStatus,
        diagnostics: Vec<SemanticDiagnostic>,
    ) -> SemanticActionResult {
        SemanticActionResult {
            request_id: request.request_id,
            status,
            revision: Some(self.revision),
            diff: SemanticDiff::default(),
            diagnostics,
        }
    }
}

/// Canonical complete outgoing Pin relation for the full graph snapshot.
/// The caller supplies current persistent Pin
/// identities; this helper does not resolve or authorize an external reference.
pub(crate) fn connected_pin_relation(
    document: CellId,
    graph: crate::GraphTarget,
    source: &SemanticRef,
    target_node: NodeId,
    target_pin: crate::BlueprintPinId,
) -> SemanticRelation {
    SemanticRelation {
        kind: semantic_name("blueprint.connected_to"),
        source: source.clone(),
        target: crate::pin_semantic_ref(document, graph, target_node, target_pin),
        label: None,
    }
}

impl SemanticProvider for BlueprintSemanticAdapter<'_> {
    fn domain(&self) -> SemanticName {
        semantic_name("cell.blueprint")
    }

    fn snapshot(&self, query: &SemanticQuery) -> Result<SemanticSnapshot, SemanticProviderError> {
        let mut nodes = self.all_nodes();
        if !query.kinds.is_empty() {
            nodes.retain(|node| query.kinds.contains(&node.kind));
        }
        if let Some(scope) = &query.scope {
            if !self.target_exists(scope) {
                return Err(SemanticProviderError::TargetNotFound(scope.to_string()));
            }
            if !query.include_descendants {
                nodes.retain(|node| &node.reference == scope);
            } else if let Some(prefix) = reference_path(scope) {
                nodes.retain(|node| {
                    reference_path(&node.reference).is_some_and(|path| {
                        path == prefix || path.starts_with(&format!("{prefix}/"))
                    })
                });
            }
        }
        nodes.sort_by(|left, right| left.reference.cmp(&right.reference));
        let offset = query
            .cursor
            .as_deref()
            .unwrap_or("0")
            .parse::<usize>()
            .map_err(|_| SemanticProviderError::InvalidQuery("cursor must be an integer".into()))?;
        let limit = query.limit.unwrap_or(256).clamp(1, 4096) as usize;
        if offset > nodes.len() {
            return Err(SemanticProviderError::InvalidQuery(
                "cursor exceeds the available node count".into(),
            ));
        }
        let end = (offset + limit).min(nodes.len());
        let next_cursor = (end < nodes.len()).then(|| end.to_string());
        let mut snapshot = SemanticSnapshot::new(self.domain(), self.revision);
        snapshot.scope.clone_from(&query.scope);
        snapshot.nodes = nodes[offset..end].to_vec();
        snapshot.next_cursor = next_cursor;
        snapshot.canonicalize();
        Ok(snapshot)
    }

    fn validate_action(
        &self,
        request: &SemanticActionRequest,
    ) -> Result<SemanticActionResult, SemanticProviderError> {
        if request
            .expected_revision
            .is_some_and(|revision| revision != self.revision)
        {
            return Ok(self.result(
                request,
                ActionStatus::Conflict,
                vec![diagnostic(
                    "semantic.revision_conflict",
                    "请求基于旧版本，请重新读取语义快照",
                    vec![request.target.clone()],
                )],
            ));
        }
        if !self.target_exists(&request.target) {
            return Err(SemanticProviderError::TargetNotFound(
                request.target.to_string(),
            ));
        }
        let descriptor = self
            .target_affordances(&request.target)
            .into_iter()
            .find(|action| action.operation == request.operation);
        let Some(descriptor) = descriptor else {
            return Ok(self.result(
                request,
                ActionStatus::Rejected,
                vec![diagnostic(
                    "semantic.action_not_available",
                    "目标在当前状态下不提供该操作",
                    vec![request.target.clone()],
                )],
            ));
        };
        if let Some(message) = validate_arguments(&descriptor, &request.arguments) {
            return Ok(self.result(
                request,
                ActionStatus::Rejected,
                vec![diagnostic(
                    "semantic.invalid_arguments",
                    &message,
                    vec![request.target.clone()],
                )],
            ));
        }
        Ok(self.result(request, ActionStatus::Validated, Vec::new()))
    }

    fn apply_action(
        &mut self,
        request: &SemanticActionRequest,
    ) -> Result<SemanticActionResult, SemanticProviderError> {
        let validation = self.validate_action(request)?;
        if validation.status != ActionStatus::Validated {
            return Ok(validation);
        }
        if request.dry_run {
            return Ok(validation);
        }
        Ok(self.result(
            request,
            ActionStatus::Unsupported,
            vec![diagnostic(
                "semantic.prototype_read_only",
                "Blueprint 语义原型尚未接入文档 Revision 和事务，因此不会修改图",
                vec![request.target.clone()],
            )],
        ))
    }
}

fn property(
    name: &str,
    value: impl IntoSemanticValue,
    mutable: bool,
) -> (SemanticName, SemanticProperty) {
    (
        semantic_name(name),
        SemanticProperty {
            value: value.into_semantic_value(),
            mutable,
            sensitive: false,
        },
    )
}

fn organization_action() -> SemanticActionDescriptor {
    action(
        "blueprint.organize",
        "整理蓝图",
        ActionRisk::Reversible,
        true,
        vec![parameter(
            "blueprint.organization",
            "显示操作",
            SemanticValueKind::Text,
        )],
    )
}

fn extract_function_action() -> SemanticActionDescriptor {
    action(
        "behavior.function_extract",
        "提取函数",
        ActionRisk::Reversible,
        true,
        vec![
            parameter("behavior.nodes", "选中节点", SemanticValueKind::List),
            parameter("behavior.name", "函数名", SemanticValueKind::Text),
            parameter("behavior.task", "异步任务", SemanticValueKind::Bool),
            parameter("behavior.pure", "纯函数", SemanticValueKind::Bool),
        ],
    )
}

fn create_node_action() -> SemanticActionDescriptor {
    let mut descriptor = action(
        "blueprint.node_create",
        "添加节点",
        ActionRisk::Reversible,
        true,
        vec![
            parameter("blueprint.node_kind", "节点类型", SemanticValueKind::Text),
            parameter("blueprint.position_x", "X", SemanticValueKind::Number),
            parameter("blueprint.position_y", "Y", SemanticValueKind::Number),
        ],
    );
    for parameter in &mut descriptor.parameters {
        if parameter.name.as_str().starts_with("blueprint.position_") {
            parameter.schema.required = false;
        }
    }
    descriptor
}

fn explain_node_action() -> SemanticActionDescriptor {
    action(
        "blueprint.node_explain",
        "解释节点",
        ActionRisk::ReadOnly,
        false,
        Vec::new(),
    )
}

fn move_node_action() -> SemanticActionDescriptor {
    action(
        "blueprint.node_move",
        "移动节点",
        ActionRisk::Reversible,
        true,
        vec![
            parameter("blueprint.position_x", "X", SemanticValueKind::Number),
            parameter("blueprint.position_y", "Y", SemanticValueKind::Number),
        ],
    )
}

fn clone_node_action() -> SemanticActionDescriptor {
    action(
        "blueprint.node_clone",
        "复制节点",
        ActionRisk::Reversible,
        true,
        vec![
            parameter("blueprint.position_x", "X", SemanticValueKind::Number),
            parameter("blueprint.position_y", "Y", SemanticValueKind::Number),
        ],
    )
}

fn create_library_call_action() -> SemanticActionDescriptor {
    let mut spec = parameter(
        "blueprint.library_spec",
        "函数库描述",
        SemanticValueKind::Text,
    );
    spec.description = Some("Complete validated LibrarySpec JSON; at most 1 MiB. Retained author metadata never supplies an executable implementation.".into());
    let mut reference = parameter(
        "blueprint.callable_ref",
        "精确函数引用",
        SemanticValueKind::Text,
    );
    reference.description =
        Some("ExactCallableRef JSON, at most 4096 bytes; must match the supplied library.".into());
    let mut source = parameter(
        "blueprint.package_source",
        "精确函数包来源",
        SemanticValueKind::Text,
    );
    source.schema.required = false;
    source.description = Some("Optional LibraryPackageSource JSON (project, asset, revision), at most 512 bytes; Project authorizes the exact descriptor. Omitted WASM source retains a non-executable placeholder.".into());
    action(
        "blueprint.library_call_create",
        "创建函数库节点",
        ActionRisk::Reversible,
        true,
        vec![
            spec,
            reference,
            source,
            fragment_offset_parameter("blueprint.position_x", "X"),
            fragment_offset_parameter("blueprint.position_y", "Y"),
        ],
    )
}

fn library_error_mode_action() -> SemanticActionDescriptor {
    let mut mode = parameter(
        "blueprint.error_mode",
        "业务错误模式",
        SemanticValueKind::Text,
    );
    mode.schema.allowed = vec![
        SemanticValue::Text("propagate".into()),
        SemanticValue::Text("capture_business".into()),
    ];
    let mut result = action(
        "blueprint.library_error_mode",
        "设置函数库业务错误模式",
        ActionRisk::Reversible,
        true,
        vec![mode],
    );
    result.description = Some("A declared-error compute Task or exact sync Number error Function can capture business errors. ABI/source/budget/cancellation failures still propagate. Existing Pin identities are retained; disconnect all added flow/error output wires before disabling capture.".into());
    result
}

fn rebind_library_call_action() -> SemanticActionDescriptor {
    let mut mode = parameter(
        "blueprint.rebind_mode",
        "重绑定方式",
        SemanticValueKind::Text,
    );
    mode.schema.allowed = vec![
        SemanticValue::Text("restore_exact".into()),
        SemanticValue::Text("compatible_upgrade".into()),
    ];
    let mut result = action(
        "blueprint.library_call_rebind",
        "重绑定精确函数包来源",
        ActionRisk::Reversible,
        true,
        vec![
            parameter(
                "blueprint.previous_callable_ref",
                "预期旧函数引用 JSON",
                SemanticValueKind::Text,
            ),
            parameter(
                "blueprint.previous_package_source",
                "预期旧来源 JSON 或 null",
                SemanticValueKind::Text,
            ),
            parameter(
                "blueprint.package_source",
                "目标精确包来源 JSON",
                SemanticValueKind::Text,
            ),
            mode,
        ],
    );
    result.description=Some("Atomically rebind every node using the selected node's import. Restore requires the original exact implementation; compatible upgrade preserves every used function specification, NodeId, PinId, override and connection. Interface changes require a separate explicit migration plan. Project validates the exact target descriptor and frozen old baseline.".into());
    result
}

fn set_property_action() -> SemanticActionDescriptor {
    action(
        "blueprint.property_set",
        "修改属性",
        ActionRisk::Reversible,
        true,
        vec![
            parameter("blueprint.property_name", "属性", SemanticValueKind::Text),
            SemanticParameter {
                name: semantic_name("blueprint.property_value"),
                label: "值".into(),
                description: Some("For blueprint.library_input/library_parameter use exactly {library.field: typed PortId/FieldId text, library.value: exact scalar, typed behavior AuthorValue object, or Null to reset}. Field identity must belong to this function. For blueprint.library_context use Null, exactly {library.binding: existing LocalTarget BindingId text}, or exactly {library.import: existing UI Resource public Number Property ImportId text}; the owning definition and host validate the complete retained declaration.".into()),
                schema: SemanticValueSchema {
                    required: true,
                    ..SemanticValueSchema::default()
                },
            },
        ],
    )
}

fn delete_node_action() -> SemanticActionDescriptor {
    action(
        "blueprint.node_delete",
        "删除节点",
        ActionRisk::Reversible,
        true,
        Vec::new(),
    )
}

fn move_nodes_action() -> SemanticActionDescriptor {
    let mut positions = parameter("blueprint.positions", "目标坐标", SemanticValueKind::List);
    let mut point = SemanticValueSchema::of_kind(SemanticValueKind::List);
    let mut number = SemanticValueSchema::of_kind(SemanticValueKind::Number);
    number.minimum = Some(-1e7);
    number.maximum = Some(1e7);
    point.item = Some(Box::new(number));
    positions.schema.item = Some(Box::new(point));
    positions.description = Some(
        "One [x,y] author position for each node reference; all targets validated before mutation"
            .into(),
    );
    action(
        "blueprint.nodes_move",
        "移动选中节点",
        ActionRisk::Reversible,
        true,
        vec![nodes_parameter(), positions],
    )
}

fn delete_nodes_action() -> SemanticActionDescriptor {
    action(
        "blueprint.nodes_delete",
        "删除选中节点",
        ActionRisk::Reversible,
        true,
        vec![nodes_parameter()],
    )
}

fn duplicate_nodes_action() -> SemanticActionDescriptor {
    action(
        "blueprint.nodes_duplicate",
        "生成选中节点副本",
        ActionRisk::Reversible,
        true,
        vec![
            nodes_parameter(),
            fragment_offset_parameter("blueprint.offset_x", "X 偏移"),
            fragment_offset_parameter("blueprint.offset_y", "Y 偏移"),
        ],
    )
}

fn paste_fragment_action() -> SemanticActionDescriptor {
    action(
        "blueprint.fragment_paste",
        "粘贴蓝图片段",
        ActionRisk::Reversible,
        true,
        vec![
            parameter("blueprint.payload", "蓝图片段", SemanticValueKind::Text),
            fragment_offset_parameter("blueprint.offset_x", "X 偏移"),
            fragment_offset_parameter("blueprint.offset_y", "Y 偏移"),
        ],
    )
}

fn fragment_offset_parameter(name: &str, label: &str) -> SemanticParameter {
    let mut value = parameter(name, label, SemanticValueKind::Number);
    value.schema.minimum = Some(-1e7);
    value.schema.maximum = Some(1e7);
    value
}

fn nodes_parameter() -> SemanticParameter {
    let mut value = parameter("blueprint.nodes", "节点", SemanticValueKind::List);
    value.schema.item = Some(Box::new(SemanticValueSchema::of_kind(
        SemanticValueKind::Reference,
    )));
    value.description = Some("1..=4096 current node references in this document".into());
    value
}

fn disconnect_port_action() -> SemanticActionDescriptor {
    action(
        "blueprint.pin_disconnect",
        "断开全部连接",
        ActionRisk::Reversible,
        true,
        Vec::new(),
    )
}

fn connect_port_action() -> SemanticActionDescriptor {
    let mut descriptor = action(
        "blueprint.pin_connect",
        "连接到输入",
        ActionRisk::Reversible,
        true,
        vec![parameter(
            "blueprint.target_pin",
            "目标 Pin",
            SemanticValueKind::Reference,
        )],
    );
    descriptor.description = Some("Exec/Flow inputs accept multiple incoming wires. Each Exec/Flow output has one continuation: reconnecting replaces only that output's old wire. Data inputs accept one value: reconnecting replaces only that input's old wire; data outputs may fan out. Duplicate wires are idempotent. No implicit parallel fork or barrier/join is created.".into());
    descriptor
}

fn action(
    operation: &str,
    label: &str,
    risk: ActionRisk,
    reversible: bool,
    parameters: Vec<SemanticParameter>,
) -> SemanticActionDescriptor {
    SemanticActionDescriptor {
        operation: semantic_name(operation),
        label: label.into(),
        description: None,
        parameters,
        permission: Some(semantic_name(if risk == ActionRisk::ReadOnly {
            "blueprint.inspect"
        } else {
            "blueprint.edit_structure"
        })),
        risk,
        reversible,
    }
}

fn parameter(name: &str, label: &str, kind: SemanticValueKind) -> SemanticParameter {
    SemanticParameter {
        name: semantic_name(name),
        label: label.into(),
        description: None,
        schema: SemanticValueSchema::of_kind(kind).required(),
    }
}

fn diagnostic(code: &str, message: &str, related: Vec<SemanticRef>) -> SemanticDiagnostic {
    SemanticDiagnostic {
        code: semantic_name(code),
        severity: SemanticSeverity::Error,
        message: message.into(),
        related,
        suggested_actions: Vec::new(),
        trace_id: None,
    }
}

fn validate_arguments(
    descriptor: &SemanticActionDescriptor,
    arguments: &BTreeMap<SemanticName, SemanticValue>,
) -> Option<String> {
    for parameter in &descriptor.parameters {
        let value = arguments.get(&parameter.name);
        if parameter.schema.required && value.is_none() {
            return Some(format!("缺少必需参数 {}", parameter.name));
        }
        let Some(value) = value else {
            continue;
        };
        if parameter
            .schema
            .kind
            .is_some_and(|expected| expected != value.kind())
        {
            return Some(format!(
                "参数 {} 类型错误，收到 {:?}",
                parameter.name,
                value.kind()
            ));
        }
        if !parameter.schema.allowed.is_empty() && !parameter.schema.allowed.contains(value) {
            return Some(format!("参数 {} 不在允许值集合中", parameter.name));
        }
        let numeric = match value {
            SemanticValue::Integer(value) => Some(*value as f64),
            SemanticValue::Number(value) => Some(*value),
            _ => None,
        };
        if let Some(value) = numeric {
            if parameter
                .schema
                .minimum
                .is_some_and(|minimum| value < minimum)
            {
                return Some(format!("参数 {} 小于最小值", parameter.name));
            }
            if parameter
                .schema
                .maximum
                .is_some_and(|maximum| value > maximum)
            {
                return Some(format!("参数 {} 大于最大值", parameter.name));
            }
        }
    }
    if let Some(name) = arguments.keys().find(|name| {
        !descriptor
            .parameters
            .iter()
            .any(|parameter| &parameter.name == *name)
    }) {
        return Some(format!("未知参数 {name}"));
    }
    None
}

fn reference_path(reference: &SemanticRef) -> Option<&str> {
    match &reference.identity {
        cell_semantics::SemanticIdentity::DocumentPath { path, .. } => Some(path.as_str()),
        _ => None,
    }
}

fn pin_kind(pin: PinType) -> SemanticName {
    semantic_name(match pin {
        PinType::Flow => "blueprint.pin.flow",
        PinType::Boolean => "blueprint.pin.boolean",
        PinType::Integer => "blueprint.pin.integer",
        PinType::Number => "blueprint.pin.number",
        PinType::String => "blueprint.pin.string",
        PinType::Text => "blueprint.pin.text",
        PinType::Color => "blueprint.pin.color",
        PinType::Name => "blueprint.pin.name",
        PinType::Vector => "blueprint.pin.vector",
        PinType::Object => "blueprint.pin.object",
        PinType::Handle => "blueprint.pin.handle",
        PinType::Resource => "blueprint.pin.resource",
        PinType::Bytes => "blueprint.pin.bytes",
        PinType::Any => "blueprint.pin.any",
        PinType::NamedType(_) => "blueprint.pin.named",
        PinType::ImportedType { .. } => "blueprint.pin.imported",
        PinType::LibraryType { .. } => "blueprint.pin.library",
        PinType::ImportedLibraryType { .. } => "blueprint.pin.imported_library",
    })
}

fn node_property_value(property: &NodeProperty) -> SemanticValue {
    match property {
        NodeProperty::Float(value) | NodeProperty::Duration(value) => SemanticValue::Number(*value),
        NodeProperty::Integer(value) => SemanticValue::Integer(*value),
        NodeProperty::Text(value) | NodeProperty::Object(value) => {
            SemanticValue::Text(value.clone())
        }
        NodeProperty::Boolean(value) => SemanticValue::Bool(*value),
        NodeProperty::Color(value) => SemanticValue::List(
            value
                .iter()
                .map(|component| SemanticValue::Number(f64::from(*component)))
                .collect(),
        ),
        NodeProperty::Vector(value) => {
            SemanticValue::List(value.iter().copied().map(SemanticValue::Number).collect())
        }
        NodeProperty::PrintString(settings) => SemanticValue::Object(BTreeMap::from([
            (
                semantic_name("blueprint.text"),
                SemanticValue::Text(settings.text.clone()),
            ),
            (
                semantic_name("blueprint.print_to_screen"),
                SemanticValue::Bool(settings.print_to_screen),
            ),
            (
                semantic_name("blueprint.print_to_log"),
                SemanticValue::Bool(settings.print_to_log),
            ),
            (
                semantic_name("blueprint.key"),
                SemanticValue::Text(settings.key.clone()),
            ),
            (
                semantic_name("blueprint.text_color"),
                SemanticValue::Text(
                    match settings.color {
                        crate::PrintStringColor::Cyan => "cyan",
                        crate::PrintStringColor::Yellow => "yellow",
                        crate::PrintStringColor::Red => "red",
                        crate::PrintStringColor::White => "white",
                    }
                    .into(),
                ),
            ),
            (
                semantic_name("blueprint.duration"),
                SemanticValue::Number(settings.duration),
            ),
        ])),
        NodeProperty::LibraryCall(_)
        | NodeProperty::Collection(_)
        | NodeProperty::Local(_)
        | NodeProperty::Variable(_)
        | NodeProperty::Event(_)
        | NodeProperty::Parameter(_)
        | NodeProperty::Binding(_)
        | NodeProperty::Export(_)
        | NodeProperty::Type(_)
        | NodeProperty::Comparison(_)
        | NodeProperty::HostCall(_)
        | NodeProperty::PublicInterface(_) => {
            SemanticValue::Text(serde_json::to_string(property).expect("pure author property"))
        }
        NodeProperty::None => SemanticValue::Null,
    }
}

fn semantic_name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("built-in Blueprint semantic names are valid")
}

trait IntoSemanticValue {
    fn into_semantic_value(self) -> SemanticValue;
}

impl IntoSemanticValue for bool {
    fn into_semantic_value(self) -> SemanticValue {
        SemanticValue::Bool(self)
    }
}

impl IntoSemanticValue for i64 {
    fn into_semantic_value(self) -> SemanticValue {
        SemanticValue::Integer(self)
    }
}

impl IntoSemanticValue for f64 {
    fn into_semantic_value(self) -> SemanticValue {
        SemanticValue::Number(self)
    }
}

impl IntoSemanticValue for String {
    fn into_semantic_value(self) -> SemanticValue {
        SemanticValue::Text(self)
    }
}

impl IntoSemanticValue for &str {
    fn into_semantic_value(self) -> SemanticValue {
        SemanticValue::Text(self.into())
    }
}

pub(crate) fn project_operation_schema() -> cell_project::ProjectDomainSchema {
    let operations = [(create_library_call_action(), "blueprint.graph"), (rebind_library_call_action(), "blueprint.node"), (library_error_mode_action(), "blueprint.node"), (extract_function_action(), "blueprint.graph"), (organization_action(), "blueprint.graph"), (create_node_action(), "blueprint.graph"), (move_nodes_action(), "blueprint.graph"), (delete_nodes_action(), "blueprint.graph"), (duplicate_nodes_action(), "blueprint.graph"), (paste_fragment_action(), "blueprint.graph"), (move_node_action(), "blueprint.node"), (clone_node_action(), "blueprint.node"),
        (set_property_action(), "blueprint.node"), (delete_node_action(), "blueprint.node"), (connect_port_action(), "blueprint.pin"), (disconnect_port_action(), "blueprint.pin")]
        .into_iter().map(|(mut action, kind)| {
            for parameter in &mut action.parameters {
                if parameter.name.as_str() == "blueprint.node_kind" {
                    parameter.schema.allowed = BlueprintNodeRegistry::new().definitions().iter().map(|definition| SemanticValue::Text(definition.kind.to_string())).collect();
                } else if parameter.name.as_str() == "blueprint.property_name" {
                    parameter.schema.allowed = ["blueprint.title", "blueprint.enabled", "blueprint.value", "blueprint.text", "blueprint.print_to_screen", "blueprint.print_to_log", "blueprint.duration", "blueprint.text_color", "blueprint.key", "blueprint.arguments","blueprint.symbol","blueprint.host_signature","blueprint.conversion_type","blueprint.comparison","blueprint.receiver_event","blueprint.collection_type","blueprint.collection_field","blueprint.collection_variant","blueprint.collection_body","blueprint.collection_count","blueprint.library_input","blueprint.library_parameter","blueprint.library_context"].into_iter().map(|name| SemanticValue::Text(name.into())).collect();
                }
            }
            action.permission = Some(semantic_name("project.domain.edit"));
            if action.description.is_none() {
                action.description = Some("Current document references are required; node/port existence, template property types and graph validity are checked during preparation.".into());
            }
            cell_project::ProjectDomainOperation { target_kinds: [semantic_name(kind)].into(), action }
        }).collect();
    cell_project::ProjectDomainSchema {
        schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
        domain: semantic_name("cell.blueprint"),
        operations,
    }
}

#[cfg(test)]
mod tests {
    use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};
    use cell_semantics::{
        ActionStatus, SemanticActionRequest, SemanticProvider, SemanticQuery, SemanticRequestId,
    };
    use math::Vec2;
    use std::collections::BTreeSet;

    use super::*;

    fn graph_target() -> crate::GraphTarget {
        let ids = cell_id::NamespacedIdGenerator::new(document_id());
        crate::GraphTarget::Definition {
            definition: ids.derive("fixture/definition"),
            graph: ids.derive("fixture/graph"),
        }
    }
    fn document_id() -> CellId {
        SequenceIdGenerator::default().next_raw()
    }

    fn request_id() -> SemanticRequestId {
        let raw = SequenceIdGenerator::new(9).next_raw();
        SemanticRequestId::from_raw(raw)
    }

    #[test]
    fn registry_covers_every_template_with_unique_stable_kinds() {
        let registry = BlueprintNodeRegistry::new();
        let kinds = registry
            .definitions()
            .iter()
            .map(|definition| definition.kind.clone())
            .collect::<BTreeSet<_>>();

        assert_eq!(registry.definitions().len(), NodeTemplate::ALL.len());
        assert_eq!(kinds.len(), NodeTemplate::ALL.len());
        for template in NodeTemplate::ALL {
            let definition = registry.definition(template);
            assert_eq!(definition.label, template.title());
            assert_eq!(definition.description, template.description());
            assert_eq!(definition.ports.len(), template.pins().len());
        }
    }

    #[test]
    fn snapshot_exposes_graph_nodes_pins_connections_and_affordances() {
        let mut editor = BlueprintEditor::new();
        let begin = editor.add_node(NodeTemplate::BeginPlay, Vec2::new(10.0, 20.0));
        let print = editor.add_node(NodeTemplate::PrintString, Vec2::new(300.0, 20.0));
        editor.connect(begin, 0, print, 0).unwrap();
        let registry = BlueprintNodeRegistry::new();
        let adapter = BlueprintSemanticAdapter::new_for_graph(
            document_id(),
            graph_target(),
            12,
            &editor,
            &registry,
        );

        let snapshot = adapter.snapshot(&SemanticQuery::default()).unwrap();

        assert_eq!(snapshot.revision, 12);
        assert_eq!(snapshot.nodes.len(), 1 + 2 + 1 + 8);
        assert!(snapshot.nodes.iter().any(|node| {
            node.kind == semantic_name("blueprint.event.begin_play")
                && node
                    .affordances
                    .iter()
                    .any(|action| action.operation == semantic_name("blueprint.node_move"))
        }));
        assert!(snapshot.nodes.iter().any(|node| {
            node.relations
                .iter()
                .any(|relation| relation.kind == semantic_name("blueprint.connected_to"))
        }));
    }

    #[test]
    fn mutation_is_discoverable_and_validatable_but_read_only_prototype_never_applies() {
        let editor = BlueprintEditor::new();
        let registry = BlueprintNodeRegistry::new();
        let mut adapter = BlueprintSemanticAdapter::new_for_graph(
            document_id(),
            graph_target(),
            4,
            &editor,
            &registry,
        );
        let request = SemanticActionRequest {
            request_id: request_id(),
            target: adapter.graph_ref(),
            operation: semantic_name("blueprint.node_create"),
            arguments: BTreeMap::from([
                (
                    semantic_name("blueprint.node_kind"),
                    SemanticValue::Text("blueprint.flow.branch".into()),
                ),
                (
                    semantic_name("blueprint.position_x"),
                    SemanticValue::Number(100.0),
                ),
                (
                    semantic_name("blueprint.position_y"),
                    SemanticValue::Number(120.0),
                ),
            ]),
            expected_revision: Some(4),
            dry_run: true,
        };

        assert_eq!(
            adapter.validate_action(&request).unwrap().status,
            ActionStatus::Validated
        );
        let apply_request = SemanticActionRequest {
            dry_run: false,
            ..request
        };
        assert_eq!(
            adapter.apply_action(&apply_request).unwrap().status,
            ActionStatus::Unsupported
        );
        assert!(editor.nodes.is_empty());
    }

    #[test]
    fn stale_revision_is_reported_as_conflict() {
        let editor = BlueprintEditor::new();
        let registry = BlueprintNodeRegistry::new();
        let adapter = BlueprintSemanticAdapter::new_for_graph(
            document_id(),
            graph_target(),
            8,
            &editor,
            &registry,
        );
        let request = SemanticActionRequest {
            request_id: request_id(),
            target: adapter.graph_ref(),
            operation: semantic_name("blueprint.node_create"),
            arguments: BTreeMap::new(),
            expected_revision: Some(7),
            dry_run: true,
        };

        let result = adapter.validate_action(&request).unwrap();
        assert_eq!(result.status, ActionStatus::Conflict);
        assert_eq!(
            result.diagnostics[0].code,
            semantic_name("semantic.revision_conflict")
        );
    }

    #[test]
    fn edit_session_applies_revisioned_actions_without_owning_undo_history() {
        let mut session = BlueprintEditSession::new_for_graph(
            document_id(),
            graph_target(),
            0,
            BlueprintEditor::new(),
        );
        let graph = session
            .snapshot(&SemanticQuery::default())
            .unwrap()
            .nodes
            .into_iter()
            .find(|node| node.kind == semantic_name("blueprint.graph.main"))
            .unwrap()
            .reference;
        let request = SemanticActionRequest {
            request_id: request_id(),
            target: graph,
            operation: semantic_name("blueprint.node_create"),
            arguments: BTreeMap::from([
                (
                    semantic_name("blueprint.node_kind"),
                    SemanticValue::Text("blueprint.flow.branch".into()),
                ),
                (
                    semantic_name("blueprint.position_x"),
                    SemanticValue::Number(100.0),
                ),
                (
                    semantic_name("blueprint.position_y"),
                    SemanticValue::Number(120.0),
                ),
            ]),
            expected_revision: Some(0),
            dry_run: false,
        };

        assert!(
            session.apply_action(&request).is_err(),
            "creating identities requires Project preparation context"
        );
        let mut ids = cell_id::SequenceIdGenerator::new(777_333_000);
        let context = cell_project::ProjectDomainPrepareContext::new(
            ids.generate(),
            db::AssetId::from_raw(document_id()),
            ids.generate(),
            cell_project::ProjectEditCursor {
                session: ids.generate(),
                seq: 0,
            },
        );
        let result = session
            .apply_action_with_context(&request, &context)
            .unwrap();

        assert_eq!(result.status, ActionStatus::Applied);
        assert_eq!(result.revision, Some(1));
        assert_eq!(session.revision(), 1);
        assert_eq!(session.editor().nodes.len(), 1);
        assert!(
            result
                .diff
                .changes
                .iter()
                .any(|change| matches!(change, cell_semantics::SemanticChange::NodeAdded { .. }))
        );
    }
}
