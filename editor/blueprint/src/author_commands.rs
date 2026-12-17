//! Pure Blueprint author command planning. No Widget, Session or storage state.
use std::collections::BTreeMap;

use cell_project::ProjectSessionErrorCode;
use cell_semantics::{SemanticName, SemanticPath, SemanticRef, SemanticValue};
use db::AssetId;
use math::Vec2;

use crate::{BlueprintEditor, BlueprintNodeRegistry, BlueprintPinId, NodeId, NodeTemplate};

pub const INPUT_EVENT_CREATE_ACTION: &str = "blueprint.input_event_create";
pub const KEY_EVENT_SET_MODIFIERS_ACTION: &str = "blueprint.key_event_set_modifiers";
pub(crate) const NODE_CREATE_INTERFACE_ARGUMENT: &str = "blueprint.interface";
pub(crate) const NODE_CREATE_VARIABLE_ARGUMENT: &str = "blueprint.variable";
pub(crate) const NODE_CREATE_HOST_OPERATION_ARGUMENT: &str = "blueprint.host_operation";
pub(crate) const KEY_EVENT_MODIFIER_ARGUMENTS: [&str; 4] = [
    "blueprint.input_command",
    "blueprint.input_control",
    "blueprint.input_alt",
    "blueprint.input_shift",
];

pub(crate) fn has_creation_binding(request: &cell_semantics::SemanticActionRequest) -> bool {
    request
        .arguments
        .contains_key(NODE_CREATE_VARIABLE_ARGUMENT)
        || request
            .arguments
            .contains_key(NODE_CREATE_INTERFACE_ARGUMENT)
        || request
            .arguments
            .contains_key(NODE_CREATE_HOST_OPERATION_ARGUMENT)
}

/// The new endpoint or data required by a connected node creation.
#[derive(Clone, Debug, PartialEq)]
pub enum ConnectedBinding {
    FirstCompatible,
    Pin(String),
    Literal(String),
    Variable(SemanticRef),
    HostOperation(blueprint::HostOperation),
    /// An embedded graph action connects the new host node's named target input.
    HostTarget(blueprint::HostOperation),
}

#[derive(Clone, Debug, PartialEq)]
pub enum BlueprintEditKind {
    Organize {
        operation: crate::organization::OrganizationOperation,
    },
    ExtractFunction {
        nodes: Vec<NodeId>,
        name: Option<String>,
        task: bool,
        pure: bool,
    },
    Create {
        template: NodeTemplate,
        position: Vec2,
    },
    /// Create a node and bind a compatible pin in a single Program edit.
    CreateConnected {
        template: NodeTemplate,
        position: Vec2,
        node: NodeId,
        pin: BlueprintPinId,
        binding: ConnectedBinding,
    },
    CreateInterfaceCall {
        template: NodeTemplate,
        interface: SemanticRef,
        position: Vec2,
    },
    CreateHostCall {
        operation: blueprint::HostOperation,
        position: Vec2,
    },
    CreateVariableAccess {
        template: NodeTemplate,
        variable: SemanticRef,
        position: Vec2,
    },
    CreateInputEvent {
        input: crate::BlueprintInput,
        position: Vec2,
    },
    CreateKeyEvent {
        binding: crate::BlueprintInputEvent,
        position: Vec2,
    },
    SetKeyEventInput {
        node: NodeId,
        input: crate::BlueprintInput,
    },
    SetKeyEventModifiers {
        node: NodeId,
        modifiers: crate::BlueprintInputModifiers,
    },
    CreateLibraryCall {
        entry: crate::LibraryCatalogEntry,
        position: Vec2,
    },
    RebindLibraryCall {
        node: NodeId,
        expected_reference: crate::function_library::ExactCallableRef,
        expected_source: Option<blueprint_definition::LibraryPackageSource>,
        source: blueprint_definition::LibraryPackageSource,
        mode: crate::function_library::LibraryRebindMode,
    },
    SetLibraryErrorMode {
        node: NodeId,
        mode: crate::LibraryErrorMode,
    },
    Move {
        node: NodeId,
        position: Vec2,
    },
    /// Absolute author positions, committed atomically for the frozen selection.
    MoveMany {
        positions: Vec<(NodeId, Vec2)>,
    },
    Clone {
        node: NodeId,
        position: Vec2,
    },
    Delete {
        node: NodeId,
    },
    DeleteMany {
        nodes: Vec<NodeId>,
    },
    DuplicateMany {
        nodes: Vec<NodeId>,
        offset: Vec2,
    },
    Paste {
        payload: String,
        offset: Vec2,
    },
    /// Move a single endpoint or split a wire with one node in a single graph transaction.
    Rewire {
        from: (NodeId, BlueprintPinId),
        to: (NodeId, BlueprintPinId),
        change: WireChange,
    },
    Connect {
        from_node: NodeId,
        from_pin: BlueprintPinId,
        to_node: NodeId,
        to_pin: BlueprintPinId,
    },
    Disconnect {
        node: NodeId,
        pin: BlueprintPinId,
    },
    SetProperty {
        node: NodeId,
        name: String,
        value: SemanticValue,
    },
    Save,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WireChange {
    Transfer {
        previous: (NodeId, BlueprintPinId),
    },
    Insert {
        node: NodeId,
        position: Vec2,
        input: BlueprintPinId,
        output: BlueprintPinId,
    },
}

pub struct BlueprintAuthorPlan {
    pub graph: crate::GraphTarget,
    pub target: SemanticRef,
    pub operation: &'static str,
    pub arguments: BTreeMap<SemanticName, SemanticValue>,
    pub label: &'static str,
}

#[derive(Debug)]
pub struct BlueprintPlanError {
    pub code: ProjectSessionErrorCode,
    pub message: &'static str,
}

fn invalid(message: &'static str) -> BlueprintPlanError {
    BlueprintPlanError {
        code: ProjectSessionErrorCode::InvalidRequest,
        message,
    }
}

fn name(value: &str) -> SemanticName {
    SemanticName::new(value).expect("static Blueprint semantic name")
}

pub fn blueprint_ref(asset: AssetId, kind: &str, path: String) -> SemanticRef {
    SemanticRef::document_path(
        name(kind),
        asset.into_raw(),
        SemanticPath::new(path).expect("Blueprint identity path"),
    )
}

fn position_valid(position: Vec2) -> bool {
    position.x.is_finite()
        && position.y.is_finite()
        && position.x.abs() <= 10_000_000.
        && position.y.abs() <= 10_000_000.
}

// Resolve the new target by its signature key inside the same candidate.
// The original endpoint stays a complete, revision-qualified pin reference.
fn connected_host_actions(
    source: SemanticRef,
    operation: blueprint::HostOperation,
    position: Vec2,
) -> BTreeMap<SemanticName, SemanticValue> {
    use SemanticValue::{List, Number, Object, Reference, Text};
    let create = Object(BTreeMap::from([
        (name("behavior.alias"), Text("host".into())),
        (
            name("behavior.operation"),
            Text("behavior.host_node_create".into()),
        ),
        (
            name("behavior.arguments"),
            Object(BTreeMap::from([
                (
                    name("behavior.operation"),
                    Text(operation.identifier().into()),
                ),
                (name("blueprint.position_x"), Number(position.x.into())),
                (name("blueprint.position_y"), Number(position.y.into())),
            ])),
        ),
    ]));
    let target = Object(BTreeMap::from([
        (name("behavior.node_alias"), Text("host".into())),
        (name("behavior.pin_key"), Text("target".into())),
    ]));
    let connect = Object(BTreeMap::from([
        (name("behavior.target"), Reference(Box::new(source))),
        (
            name("behavior.operation"),
            Text("blueprint.pin_connect".into()),
        ),
        (
            name("behavior.arguments"),
            Object(BTreeMap::from([(name("blueprint.target_pin"), target)])),
        ),
    ]));
    BTreeMap::from([(name("behavior.actions"), List(vec![create, connect]))])
}

impl BlueprintAuthorPlan {
    pub fn from_kind_for_graph(
        asset: AssetId,
        graph: crate::GraphTarget,
        document: &BlueprintEditor,
        kind: BlueprintEditKind,
    ) -> Result<Option<Self>, BlueprintPlanError> {
        let node_ref = |node: NodeId| crate::node_semantic_ref(asset.into_raw(), graph, node);
        let pin_ref = |node: NodeId, pin: BlueprintPinId| {
            crate::pin_semantic_ref(asset.into_raw(), graph, node, pin)
        };
        let graph_ref = || crate::graph_semantic_ref(asset.into_raw(), graph);
        let mut arguments = BTreeMap::new();
        let (target, operation, label) = match kind {
            BlueprintEditKind::Organize { operation } => {
                let value = serde_json::to_string(&operation)
                    .map_err(|_| invalid("invalid organization operation"))?;
                arguments.insert(name("blueprint.organization"), SemanticValue::Text(value));
                (graph_ref(), "blueprint.organize", "整理蓝图")
            }
            BlueprintEditKind::ExtractFunction {
                nodes,
                name: label,
                task,
                pure,
            } => {
                arguments.insert(
                    name("behavior.nodes"),
                    SemanticValue::List(
                        nodes
                            .into_iter()
                            .map(|node| SemanticValue::Reference(Box::new(node_ref(node))))
                            .collect(),
                    ),
                );
                if let Some(label) = label {
                    arguments.insert(name("behavior.name"), SemanticValue::Text(label));
                }
                arguments.insert(name("behavior.task"), SemanticValue::Bool(task));
                arguments.insert(name("behavior.pure"), SemanticValue::Bool(pure));
                (graph_ref(), "behavior.function_extract", "提取蓝图函数")
            }
            BlueprintEditKind::RebindLibraryCall {
                node,
                expected_reference,
                expected_source,
                source,
                mode,
            } => {
                if !document
                    .nodes
                    .iter()
                    .any(|n| n.id == node && n.template == NodeTemplate::LibraryCall)
                {
                    return Err(invalid("重绑定目标必须是现有函数库节点"));
                }
                let reference = serde_json::to_string(&expected_reference)
                    .map_err(|_| invalid("旧函数引用无法编码"))?;
                if reference.len() > 4096 {
                    return Err(invalid("旧函数引用超过预算"));
                }
                arguments.insert(
                    name("blueprint.previous_callable_ref"),
                    SemanticValue::Text(reference),
                );
                arguments.insert(
                    name("blueprint.previous_package_source"),
                    SemanticValue::Text(
                        serde_json::to_string(&expected_source)
                            .map_err(|_| invalid("旧函数来源无法编码"))?,
                    ),
                );
                arguments.insert(
                    name("blueprint.package_source"),
                    SemanticValue::Text(
                        serde_json::to_string(&source)
                            .map_err(|_| invalid("目标函数来源无法编码"))?,
                    ),
                );
                arguments.insert(
                    name("blueprint.rebind_mode"),
                    SemanticValue::Text(mode.as_str().into()),
                );
                (
                    node_ref(node),
                    "blueprint.library_call_rebind",
                    "重绑定精确函数包来源",
                )
            }
            BlueprintEditKind::SetLibraryErrorMode { node, mode } => {
                if !document.nodes.iter().any(|candidate| {
                    candidate.id == node && candidate.template == NodeTemplate::LibraryCall
                }) {
                    return Err(invalid("错误模式目标必须是现有函数库节点"));
                }
                arguments.insert(
                    name("blueprint.error_mode"),
                    SemanticValue::Text(
                        crate::library_error_authoring::error_mode_name(mode).into(),
                    ),
                );
                (
                    node_ref(node),
                    "blueprint.library_error_mode",
                    "设置函数库业务错误模式",
                )
            }
            BlueprintEditKind::CreateLibraryCall { entry, position } => {
                if !position_valid(position) || document.nodes.len() >= 4096 {
                    return Err(invalid("节点位置无效或已超过节点预算"));
                }
                entry.validate().map_err(|_| invalid("函数库契约无效"))?;
                let library = serde_json::to_string(entry.library.as_ref())
                    .map_err(|_| invalid("函数库描述无法编码"))?;
                let reference = serde_json::to_string(&entry.reference)
                    .map_err(|_| invalid("函数引用无法编码"))?;
                if library.len() > 1024 * 1024 || reference.len() > 4096 {
                    return Err(invalid("函数库描述超过预算"));
                }
                if let Some(source) = entry.package_source {
                    arguments.insert(
                        name("blueprint.package_source"),
                        SemanticValue::Text(
                            serde_json::to_string(&source)
                                .map_err(|_| invalid("函数包来源无法编码"))?,
                        ),
                    );
                }
                arguments.insert(name("blueprint.library_spec"), SemanticValue::Text(library));
                arguments.insert(
                    name("blueprint.callable_ref"),
                    SemanticValue::Text(reference),
                );
                arguments.insert(
                    name("blueprint.position_x"),
                    SemanticValue::Number(position.x as f64),
                );
                arguments.insert(
                    name("blueprint.position_y"),
                    SemanticValue::Number(position.y as f64),
                );
                (
                    graph_ref(),
                    "blueprint.library_call_create",
                    "创建函数库节点",
                )
            }
            BlueprintEditKind::CreateHostCall {
                operation,
                position,
            } => {
                if !position_valid(position) || document.nodes.len() >= 4096 {
                    return Err(invalid("节点位置无效或已超过节点预算"));
                }
                arguments.insert(
                    name("behavior.operation"),
                    SemanticValue::Text(operation.identifier().into()),
                );
                arguments.insert(
                    name("blueprint.position_x"),
                    SemanticValue::Number(position.x.into()),
                );
                arguments.insert(
                    name("blueprint.position_y"),
                    SemanticValue::Number(position.y.into()),
                );
                (graph_ref(), "behavior.host_node_create", "创建宿主节点")
            }
            create @ (BlueprintEditKind::Create { template, position }
            | BlueprintEditKind::CreateConnected {
                template, position, ..
            }
            | BlueprintEditKind::CreateInterfaceCall {
                template, position, ..
            }
            | BlueprintEditKind::CreateVariableAccess {
                template, position, ..
            }) => {
                if !position_valid(position) || document.nodes.len() >= 4096 {
                    return Err(invalid("节点位置无效或已超过节点预算"));
                }
                if let BlueprintEditKind::CreateConnected {
                    node, pin, binding, ..
                } = create
                {
                    if document.node(node).and_then(|n| n.pin_index(pin)).is_none() {
                        return Err(invalid("原引脚已失效"));
                    }
                    arguments.insert(
                        name("blueprint.connect_pin"),
                        SemanticValue::Reference(Box::new(pin_ref(node, pin))),
                    );
                    match binding {
                        ConnectedBinding::FirstCompatible => {}
                        ConnectedBinding::Pin(key) => {
                            arguments.insert(name("blueprint.new_pin"), SemanticValue::Text(key));
                        }
                        ConnectedBinding::Literal(value) => {
                            arguments.insert(
                                name("blueprint.initial_value"),
                                SemanticValue::Text(value),
                            );
                        }
                        ConnectedBinding::Variable(variable) => {
                            arguments.insert(
                                name(NODE_CREATE_VARIABLE_ARGUMENT),
                                SemanticValue::Reference(Box::new(variable)),
                            );
                        }
                        ConnectedBinding::HostOperation(operation) => {
                            arguments.insert(
                                name(NODE_CREATE_HOST_OPERATION_ARGUMENT),
                                SemanticValue::Text(operation.identifier().into()),
                            );
                        }
                        ConnectedBinding::HostTarget(operation) => {
                            let expected = match operation.kind() {
                                blueprint::HostOperationKind::Command => NodeTemplate::HostCommand,
                                blueprint::HostOperationKind::Query => NodeTemplate::HostQuery,
                                blueprint::HostOperationKind::Task => NodeTemplate::HostTask,
                            };
                            if template != expected {
                                return Err(invalid("宿主操作与节点类型不符"));
                            }
                            let is_binding = document.node(node).is_some_and(|source| {
                                source.template == NodeTemplate::GetBinding
                                    && source
                                        .pin_index(pin)
                                        .and_then(|i| source.pin(i))
                                        .is_some_and(|p| {
                                            p.direction == crate::PinDirection::Output
                                                && p.data_type == crate::PinType::Handle
                                        })
                            });
                            if !is_binding {
                                return Err(invalid("需要有效的局部绑定输出引脚"));
                            }
                            let source = pin_ref(node, pin);
                            return Ok(Some(Self {
                                graph,
                                target: graph_ref(),
                                operation: crate::behavior::graph_actions::OPERATION,
                                arguments: connected_host_actions(source, operation, position),
                                label: "创建并连接宿主操作",
                            }));
                        }
                    }
                } else if let BlueprintEditKind::CreateInterfaceCall { interface, .. } = create {
                    if !matches!(
                        template,
                        NodeTemplate::CallFunction | NodeTemplate::CallTask
                    ) {
                        return Err(invalid("调用绑定仅适用于函数或任务调用节点"));
                    }
                    arguments.insert(
                        name(NODE_CREATE_INTERFACE_ARGUMENT),
                        SemanticValue::Reference(Box::new(interface)),
                    );
                } else if let BlueprintEditKind::CreateVariableAccess { variable, .. } = create {
                    arguments.insert(
                        name(NODE_CREATE_VARIABLE_ARGUMENT),
                        SemanticValue::Reference(Box::new(variable)),
                    );
                }
                arguments.insert(
                    name("blueprint.node_kind"),
                    SemanticValue::Text(
                        BlueprintNodeRegistry::new()
                            .definition(template)
                            .kind
                            .to_string(),
                    ),
                );
                arguments.insert(
                    name("blueprint.position_x"),
                    SemanticValue::Number(position.x as f64),
                );
                arguments.insert(
                    name("blueprint.position_y"),
                    SemanticValue::Number(position.y as f64),
                );
                (graph_ref(), "blueprint.node_create", "创建蓝图节点")
            }
            BlueprintEditKind::CreateInputEvent { input, position } => {
                if !position_valid(position) || document.nodes.len() >= 4096 {
                    return Err(invalid("节点位置无效或已超过节点预算"));
                }
                arguments.insert(
                    name("blueprint.input_key"),
                    SemanticValue::Text(input.id().into()),
                );
                arguments.insert(
                    name("blueprint.position_x"),
                    SemanticValue::Number(f64::from(position.x)),
                );
                arguments.insert(
                    name("blueprint.position_y"),
                    SemanticValue::Number(f64::from(position.y)),
                );
                (graph_ref(), INPUT_EVENT_CREATE_ACTION, "创建输入事件")
            }
            BlueprintEditKind::CreateKeyEvent { binding, position } => {
                if !position_valid(position) || document.nodes.len() >= 4096 {
                    return Err(invalid("节点位置无效或已超过节点预算"));
                }
                arguments.insert(
                    name("behavior.host_event"),
                    SemanticValue::Text(binding.host_event()),
                );
                arguments.insert(
                    name("blueprint.position_x"),
                    SemanticValue::Number(f64::from(position.x)),
                );
                arguments.insert(
                    name("blueprint.position_y"),
                    SemanticValue::Number(f64::from(position.y)),
                );
                (
                    graph_ref(),
                    "blueprint.key_event_create",
                    "创建键鼠输入事件",
                )
            }
            BlueprintEditKind::SetKeyEventInput { node, input } => {
                arguments.insert(
                    name("blueprint.input_key"),
                    SemanticValue::Text(input.id().into()),
                );
                (
                    node_ref(node),
                    "blueprint.key_event_set_input",
                    "设置键鼠输入",
                )
            }
            BlueprintEditKind::SetKeyEventModifiers { node, modifiers } => {
                let values = [
                    modifiers.command,
                    modifiers.control,
                    modifiers.alt,
                    modifiers.shift,
                ];
                arguments.extend(
                    KEY_EVENT_MODIFIER_ARGUMENTS
                        .into_iter()
                        .zip(values)
                        .map(|(argument, value)| (name(argument), SemanticValue::Bool(value))),
                );
                (
                    node_ref(node),
                    KEY_EVENT_SET_MODIFIERS_ACTION,
                    "设置键鼠修饰键",
                )
            }
            BlueprintEditKind::Move { node, position } => {
                // One confirmed move uses the same graph-qualified Command as
                // a frozen selection of one. Author before/source/permission
                // checks remain in the normal owning Adapter/Project prepare.
                return Self::from_kind_for_graph(
                    asset,
                    graph,
                    document,
                    BlueprintEditKind::MoveMany {
                        positions: vec![(node, position)],
                    },
                )
                .map(|plan| {
                    plan.map(|mut plan| {
                        plan.label = "移动蓝图节点";
                        plan
                    })
                });
            }
            BlueprintEditKind::MoveMany { positions } => {
                if positions.is_empty()
                    || positions.len() > 4096
                    || positions
                        .iter()
                        .any(|(_, position)| !position_valid(*position))
                {
                    return Err(invalid("批量节点位置无效或超过节点预算"));
                }
                arguments.insert(
                    name("blueprint.nodes"),
                    SemanticValue::List(
                        positions
                            .iter()
                            .map(|(node, _)| SemanticValue::Reference(Box::new(node_ref(*node))))
                            .collect(),
                    ),
                );
                arguments.insert(
                    name("blueprint.positions"),
                    SemanticValue::List(
                        positions
                            .iter()
                            .map(|(_, position)| {
                                SemanticValue::List(vec![
                                    SemanticValue::Number(position.x as f64),
                                    SemanticValue::Number(position.y as f64),
                                ])
                            })
                            .collect(),
                    ),
                );
                (graph_ref(), "blueprint.nodes_move", "移动蓝图选择")
            }
            BlueprintEditKind::Clone { node, position } => {
                if !position_valid(position) || document.nodes.len() >= 4096 {
                    return Err(invalid("节点位置无效或已超过节点预算"));
                }
                arguments.insert(
                    name("blueprint.position_x"),
                    SemanticValue::Number(position.x as f64),
                );
                arguments.insert(
                    name("blueprint.position_y"),
                    SemanticValue::Number(position.y as f64),
                );
                (node_ref(node), "blueprint.node_clone", "复制蓝图节点")
            }
            BlueprintEditKind::Delete { node } => {
                (node_ref(node), "blueprint.node_delete", "删除蓝图节点")
            }
            BlueprintEditKind::DeleteMany { nodes } => {
                arguments.insert(
                    name("blueprint.nodes"),
                    SemanticValue::List(
                        nodes
                            .into_iter()
                            .map(|node| SemanticValue::Reference(Box::new(node_ref(node))))
                            .collect(),
                    ),
                );
                (graph_ref(), "blueprint.nodes_delete", "删除蓝图选择")
            }
            BlueprintEditKind::DuplicateMany { nodes, offset } => {
                arguments.insert(
                    name("blueprint.nodes"),
                    SemanticValue::List(
                        nodes
                            .into_iter()
                            .map(|node| SemanticValue::Reference(Box::new(node_ref(node))))
                            .collect(),
                    ),
                );
                arguments.insert(
                    name("blueprint.offset_x"),
                    SemanticValue::Number(offset.x as f64),
                );
                arguments.insert(
                    name("blueprint.offset_y"),
                    SemanticValue::Number(offset.y as f64),
                );
                (graph_ref(), "blueprint.nodes_duplicate", "生成蓝图选择副本")
            }
            BlueprintEditKind::Paste { payload, offset } => {
                arguments.insert(name("blueprint.payload"), SemanticValue::Text(payload));
                arguments.insert(
                    name("blueprint.offset_x"),
                    SemanticValue::Number(offset.x as f64),
                );
                arguments.insert(
                    name("blueprint.offset_y"),
                    SemanticValue::Number(offset.y as f64),
                );
                (graph_ref(), "blueprint.fragment_paste", "粘贴蓝图节点")
            }
            BlueprintEditKind::Rewire { from, to, change } => {
                let connect =
                    |(from_node, from_pin), (to_node, to_pin)| BlueprintEditKind::Connect {
                        from_node,
                        from_pin,
                        to_node,
                        to_pin,
                    };
                let mut steps = Vec::with_capacity(3);
                let label = match change {
                    WireChange::Transfer {
                        previous: (node, pin),
                    } => {
                        steps.push(BlueprintEditKind::Disconnect { node, pin });
                        steps.push(connect(from, to));
                        "迁移蓝图连线"
                    }
                    WireChange::Insert {
                        node,
                        position,
                        input,
                        output,
                    } => {
                        steps.push(BlueprintEditKind::Move { node, position });
                        // Replace the occupied endpoint before adding the other leg.
                        let first = connect(from, (node, input));
                        let second = connect((node, output), to);
                        let source = document
                            .node(from.0)
                            .ok_or_else(|| invalid("连线起点已失效"))?;
                        let index = source
                            .pin_index(from.1)
                            .ok_or_else(|| invalid("连线起点已失效"))?;
                        if source
                            .pin(index)
                            .is_some_and(|p| p.data_type == crate::PinType::Flow)
                        {
                            steps.extend([first, second]);
                        } else {
                            steps.extend([second, first]);
                        }
                        "插入蓝图节点"
                    }
                };
                let mut rows = Vec::with_capacity(steps.len());
                for step in steps {
                    let plan = Self::from_kind_for_graph(asset, graph, document, step)?
                        .ok_or_else(|| invalid("连线操作已失效"))?;
                    rows.push(SemanticValue::Object(BTreeMap::from([
                        (
                            name("behavior.target"),
                            SemanticValue::Reference(Box::new(plan.target)),
                        ),
                        (
                            name("behavior.operation"),
                            SemanticValue::Text(plan.operation.into()),
                        ),
                        (
                            name("behavior.arguments"),
                            SemanticValue::Object(plan.arguments),
                        ),
                    ])));
                }
                arguments.insert(name("behavior.actions"), SemanticValue::List(rows));
                (
                    graph_ref(),
                    crate::behavior::graph_actions::OPERATION,
                    label,
                )
            }
            BlueprintEditKind::Connect {
                from_node,
                from_pin,
                to_node,
                to_pin,
            } => {
                // 预算由最终候选检查；替换或重复连接不一定增加边数。
                arguments.insert(
                    name("blueprint.target_pin"),
                    SemanticValue::Reference(Box::new(pin_ref(to_node, to_pin))),
                );
                (
                    pin_ref(from_node, from_pin),
                    "blueprint.pin_connect",
                    "连接蓝图引脚",
                )
            }
            BlueprintEditKind::Disconnect { node, pin } => (
                pin_ref(node, pin),
                "blueprint.pin_disconnect",
                "断开蓝图引脚",
            ),
            BlueprintEditKind::SetProperty {
                node,
                name: property,
                value,
            } => {
                arguments.insert(
                    name("blueprint.property_name"),
                    SemanticValue::Text(property),
                );
                arguments.insert(name("blueprint.property_value"), value);
                (node_ref(node), "blueprint.property_set", "修改蓝图属性")
            }
            BlueprintEditKind::Save => return Ok(None),
        };
        Ok(Some(Self {
            graph,
            target,
            operation,
            arguments,
            label,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;

    fn graph_target() -> crate::GraphTarget {
        let mut ids = cell_id::SequenceIdGenerator::new(4_710_000);
        crate::GraphTarget::Definition {
            definition: ids.generate(),
            graph: ids.generate(),
        }
    }
    #[test]
    fn wire_planning_does_not_guess_net_growth_from_the_old_edge_count() {
        let mut ids = cell_id::SequenceIdGenerator::new(4_720_000);
        let asset = ids.generate();
        let from = crate::BlueprintNode::new(ids.generate(), NodeTemplate::Float, Vec2::ZERO);
        let to = crate::BlueprintNode::new(ids.generate(), NodeTemplate::Add, Vec2::ZERO);
        let edge = crate::BlueprintConnection {
            from_node: from.id,
            from_pin: 0,
            to_node: to.id,
            to_pin: 0,
            data_type: crate::PinType::Number,
        };
        let mut document = BlueprintEditor::new();
        document.nodes = vec![from, to];
        // 只验证规划职责：这是 synthetic 计数夹具，重复边并非合法作者图。
        // 实际图、结果预算及原子性由正式候选 reducer 验证，而不由旧 count 猜测。
        document.connections = vec![edge; 16_384];
        let plan = BlueprintAuthorPlan::from_kind_for_graph(
            asset,
            graph_target(),
            &document,
            BlueprintEditKind::Connect {
                from_node: edge.from_node,
                from_pin: document.nodes[0].pin_id(0).unwrap(),
                to_node: edge.to_node,
                to_pin: document.nodes[1].pin_id(0).unwrap(),
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(plan.operation, "blueprint.pin_connect");
    }
    #[test]
    fn property_and_pin_plans_bind_complete_author_identity() {
        let mut ids = cell_id::SystemIdGenerator;
        let asset: AssetId = ids.generate();
        let node: NodeId = ids.generate();
        let pin: BlueprintPinId = ids.generate();
        let other_node: NodeId = ids.generate();
        let other_pin: BlueprintPinId = ids.generate();
        let document = BlueprintEditor::new();
        let property = BlueprintAuthorPlan::from_kind_for_graph(
            asset,
            graph_target(),
            &document,
            BlueprintEditKind::SetProperty {
                node,
                name: "blueprint.enabled".into(),
                value: SemanticValue::Bool(false),
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            property.target,
            blueprint_ref(asset, "blueprint.node", graph_target().node_path(node))
        );
        assert_eq!(
            property.arguments[&name("blueprint.property_value")],
            SemanticValue::Bool(false)
        );
        let connected = BlueprintAuthorPlan::from_kind_for_graph(
            asset,
            graph_target(),
            &document,
            BlueprintEditKind::Connect {
                from_node: node,
                from_pin: pin,
                to_node: other_node,
                to_pin: other_pin,
            },
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            connected.target,
            blueprint_ref(asset, "blueprint.pin", graph_target().pin_path(node, pin))
        );
        assert_eq!(
            connected.arguments[&name("blueprint.target_pin")],
            SemanticValue::Reference(Box::new(blueprint_ref(
                asset,
                "blueprint.pin",
                graph_target().pin_path(other_node, other_pin)
            )))
        );
    }

    #[test]
    fn invalid_position_never_produces_a_partial_command() {
        let mut ids = cell_id::SystemIdGenerator;
        let asset: AssetId = ids.generate();
        let node: NodeId = ids.generate();
        let document = BlueprintEditor::new();
        assert!(matches!(
            BlueprintAuthorPlan::from_kind_for_graph(
                asset,
                graph_target(),
                &document,
                BlueprintEditKind::MoveMany {
                    positions: vec![(node, Vec2::new(f32::NAN, 1.))]
                }
            ),
            Err(BlueprintPlanError {
                code: ProjectSessionErrorCode::InvalidRequest,
                ..
            })
        ));
        assert!(
            BlueprintAuthorPlan::from_kind_for_graph(
                asset,
                graph_target(),
                &document,
                BlueprintEditKind::Save
            )
            .unwrap()
            .is_none()
        );
    }
}
