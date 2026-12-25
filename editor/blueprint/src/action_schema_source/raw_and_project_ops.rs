//! 蓝图基础值 Schema、节点类型枚举与原始/项目级动作定义表。

use super::*;

pub(super) const EMPTY_ALLOWED: [SchemaValueSource<'static>; 0] = [];
pub(super) const REF_SCHEMA: ValueSchemaSource<'static> =
    ValueSchemaSource::kind(SemanticValueKind::Reference);
pub(super) const OBJECT_SCHEMA: ValueSchemaSource<'static> =
    ValueSchemaSource::kind(SemanticValueKind::Object);
pub(super) const NUMBER_SCHEMA: ValueSchemaSource<'static> = ValueSchemaSource {
    minimum: Some(-1e7),
    maximum: Some(1e7),
    ..ValueSchemaSource::kind(SemanticValueKind::Number)
};
pub(super) const POINT_SCHEMA: ValueSchemaSource<'static> = ValueSchemaSource {
    item: Some(&NUMBER_SCHEMA),
    ..ValueSchemaSource::kind(SemanticValueKind::List)
};
pub const fn blueprint_node_kind(template: crate::NodeTemplate) -> &'static str {
    match template {
        crate::NodeTemplate::BeginPlay => "blueprint.event.begin_play",
        crate::NodeTemplate::InputEvent => "blueprint.event.input",
        crate::NodeTemplate::FunctionEntry => "blueprint.function.entry",
        crate::NodeTemplate::LibraryCall => "blueprint.library.call",
        crate::NodeTemplate::Branch => "blueprint.flow.branch",
        crate::NodeTemplate::SwitchOnInt => "blueprint.flow.switch_on_int",
        crate::NodeTemplate::SwitchOnString => "blueprint.flow.switch_on_string",
        crate::NodeTemplate::DoN => "blueprint.flow.do_n",
        crate::NodeTemplate::DoOnce => "blueprint.flow.do_once",
        crate::NodeTemplate::FlipFlop => "blueprint.flow.flip_flop",
        crate::NodeTemplate::ForLoop => "blueprint.flow.for_loop",
        crate::NodeTemplate::ForLoopWithBreak => "blueprint.flow.for_loop_with_break",
        crate::NodeTemplate::Gate => "blueprint.flow.gate",
        crate::NodeTemplate::MultiGate => "blueprint.flow.multi_gate",
        crate::NodeTemplate::Sequence => "blueprint.flow.sequence",
        crate::NodeTemplate::WhileLoop => "blueprint.flow.while_loop",
        crate::NodeTemplate::Boolean => "blueprint.data.boolean",
        crate::NodeTemplate::Integer => "blueprint.data.integer",
        crate::NodeTemplate::Float => "blueprint.data.float",
        crate::NodeTemplate::String => "blueprint.data.string",
        crate::NodeTemplate::Text => "blueprint.data.text",
        crate::NodeTemplate::Name => "blueprint.data.name",
        crate::NodeTemplate::Color => "blueprint.data.color",
        crate::NodeTemplate::Vector => "blueprint.data.vector",
        crate::NodeTemplate::Object => "blueprint.data.object",
        crate::NodeTemplate::Add => "blueprint.math.add",
        crate::NodeTemplate::Multiply => "blueprint.math.multiply",
        crate::NodeTemplate::MathExpression => "blueprint.math.expression",
        crate::NodeTemplate::PrintString => "blueprint.output.print_string",
        crate::NodeTemplate::Delay => "blueprint.flow.delay",
        crate::NodeTemplate::FormatText => "blueprint.text.format",
        crate::NodeTemplate::Append => "blueprint.text.append",
        crate::NodeTemplate::Timeline => "blueprint.animation.timeline",
        crate::NodeTemplate::ArrayMake => "blueprint.collection.array_make",
        crate::NodeTemplate::ArrayGet => "blueprint.collection.array_get",
        crate::NodeTemplate::ArraySet => "blueprint.collection.array_set",
        crate::NodeTemplate::StructMake => "blueprint.collection.struct_make",
        crate::NodeTemplate::StructGet => "blueprint.collection.struct_get",
        crate::NodeTemplate::StructSet => "blueprint.collection.struct_set",
        crate::NodeTemplate::EnumConst => "blueprint.collection.enum_const",
        crate::NodeTemplate::EnumIs => "blueprint.collection.enum_is",
        crate::NodeTemplate::ForEach => "blueprint.collection.for_each",
        crate::NodeTemplate::GetLocal => "blueprint.program.get_local",
        crate::NodeTemplate::SetLocal => "blueprint.program.set_local",
        crate::NodeTemplate::GetVariable => "blueprint.program.get_variable",
        crate::NodeTemplate::SetVariable => "blueprint.program.set_variable",
        crate::NodeTemplate::SelfValue => "blueprint.program.self_value",
        crate::NodeTemplate::OwnerValue => "blueprint.program.owner_value",
        crate::NodeTemplate::EventParameter => "blueprint.program.event_parameter",
        crate::NodeTemplate::Convert => "blueprint.program.convert",
        crate::NodeTemplate::Compare => "blueprint.program.compare",
        crate::NodeTemplate::Subtract => "blueprint.program.subtract",
        crate::NodeTemplate::Divide => "blueprint.program.divide",
        crate::NodeTemplate::Not => "blueprint.program.not",
        crate::NodeTemplate::And => "blueprint.logic.and",
        crate::NodeTemplate::Or => "blueprint.logic.or",
        crate::NodeTemplate::NearlyEqual => "blueprint.math.nearly_equal",
        crate::NodeTemplate::Clamp => "blueprint.math.clamp",
        crate::NodeTemplate::Select => "blueprint.flow.select",
        crate::NodeTemplate::SelectInt => "blueprint.flow.select_int",
        crate::NodeTemplate::EmitEvent => "blueprint.program.emit_event",
        crate::NodeTemplate::WaitEvent => "blueprint.program.wait_event",
        crate::NodeTemplate::Yield => "blueprint.program.yield",
        crate::NodeTemplate::GetBinding => "blueprint.program.get_binding",
        crate::NodeTemplate::HostQuery => "blueprint.program.host_query",
        crate::NodeTemplate::HostCommand => "blueprint.program.host_command",
        crate::NodeTemplate::HostTask => "blueprint.program.host_task",
        crate::NodeTemplate::CallFunction => "blueprint.program.call_function",
        crate::NodeTemplate::CallTask => "blueprint.program.call_task",
        crate::NodeTemplate::Return => "blueprint.program.return",
        crate::NodeTemplate::PublicCall => "blueprint.public.call",
        crate::NodeTemplate::GetPublicProperty => "blueprint.public.get_property",
        crate::NodeTemplate::SetPublicProperty => "blueprint.public.set_property",
        crate::NodeTemplate::SubscribePublicSignal => "blueprint.public.subscribe",
    }
}
pub(super) struct NodeKindValues;
impl sealed::AllowedValues for NodeKindValues {}
impl SchemaAllowedValues for NodeKindValues {
    fn len(&self) -> usize {
        crate::NodeTemplate::ALL.len()
    }
    fn value(&self, index: usize) -> Option<SchemaValueSource<'_>> {
        crate::NodeTemplate::ALL
            .get(index)
            .map(|template| SchemaValueSource::Text(blueprint_node_kind(*template)))
    }
}
pub(super) static NODE_KIND_VALUES: NodeKindValues = NodeKindValues;
pub(super) const RAW_ACTIONS: &[ActionSource<'static>] = &[
    ActionSource {
        operation: "blueprint.organize",
        label: "整理蓝图",
        description: None,
        parameters: &[ParameterSource {
            name: "blueprint.organization",
            label: "显示操作",
            description: None,
            schema: ValueSchemaSource {
                kind: Some(SemanticValueKind::Text),
                required: true,
                minimum: None,
                maximum: None,
                allowed: &EMPTY_ALLOWED,
                item: None,
            },
        }],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "behavior.function_extract",
        label: "提取函数",
        description: None,
        parameters: &[
            ParameterSource {
                name: "behavior.nodes",
                label: "选中节点",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::List),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "behavior.name",
                label: "函数名",
                description: Some("省略时从当前图与接口名称中选择可用的默认名。"),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: false,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "behavior.task",
                label: "异步任务",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Bool),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "behavior.pure",
                label: "纯函数",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Bool),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.node_create",
        label: "添加节点",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.node_kind",
                label: "节点类型",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.position_x",
                label: "X",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: false,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.position_y",
                label: "Y",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: false,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.node_explain",
        label: "解释节点",
        description: None,
        parameters: &[],
        permission: Some("blueprint.inspect"),
        risk: ActionRisk::ReadOnly,
        reversible: false,
    },
    ActionSource {
        operation: "blueprint.node_move",
        label: "移动节点",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.position_x",
                label: "X",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.position_y",
                label: "Y",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.node_clone",
        label: "复制节点",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.position_x",
                label: "X",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.position_y",
                label: "Y",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.library_call_create",
        label: "创建函数库节点",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.library_spec",
                label: "函数库描述",
                description: Some(
                    "Complete validated LibrarySpec JSON; at most 1 MiB. Retained author metadata never supplies an executable implementation.",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.callable_ref",
                label: "精确函数引用",
                description: Some(
                    "ExactCallableRef JSON, at most 4096 bytes; must match the supplied library.",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.package_source",
                label: "精确函数包来源",
                description: Some(
                    "Optional LibraryPackageSource JSON (project, asset, revision), at most 512 bytes; Project authorizes the exact descriptor. Omitted WASM source retains a non-executable placeholder.",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: false,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.position_x",
                label: "X",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: Some(-1e7),
                    maximum: Some(1e7),
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.position_y",
                label: "Y",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: Some(-1e7),
                    maximum: Some(1e7),
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.library_error_mode",
        label: "设置函数库业务错误模式",
        description: Some(
            "A declared-error compute Task or exact sync Number error Function can capture business errors. ABI/source/budget/cancellation failures still propagate. Existing Pin identities are retained; disconnect all added flow/error output wires before disabling capture.",
        ),
        parameters: &[ParameterSource {
            name: "blueprint.error_mode",
            label: "业务错误模式",
            description: None,
            schema: ValueSchemaSource {
                kind: Some(SemanticValueKind::Text),
                required: true,
                minimum: None,
                maximum: None,
                allowed: &[
                    SchemaValueSource::Text("propagate"),
                    SchemaValueSource::Text("capture_business"),
                ],
                item: None,
            },
        }],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.library_call_rebind",
        label: "重绑定精确函数包来源",
        description: Some(
            "Atomically rebind every node using the selected node's import. Restore requires the original exact implementation; compatible upgrade preserves every used function specification, NodeId, PinId, override and connection. Interface changes require a separate explicit migration plan. Project validates the exact target descriptor and frozen old baseline.",
        ),
        parameters: &[
            ParameterSource {
                name: "blueprint.previous_callable_ref",
                label: "预期旧函数引用 JSON",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.previous_package_source",
                label: "预期旧来源 JSON 或 null",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.package_source",
                label: "目标精确包来源 JSON",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.rebind_mode",
                label: "重绑定方式",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &[
                        SchemaValueSource::Text("restore_exact"),
                        SchemaValueSource::Text("compatible_upgrade"),
                    ],
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.property_set",
        label: "修改属性",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.property_name",
                label: "属性",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.property_value",
                label: "值",
                description: Some(
                    "For blueprint.width/blueprint.height use a finite number greater than 0 and at most 10000000 in graph units. For blueprint.timeline use an fcurve string: fcurve;<length>;<use_last_keyframe>,<auto_play>,<looping>,<ignore_time_dilation>|F:<id>:<name>:<t>,<v>,<interp:S|L|B|SI|Q2|Q3|Q4|Q5|EX|CI|BK|BO|EL>,<easing:A|I|O|IO>,<hl_x>,<hl_y>,<hl_type:A|F|V|U|C>,<hr_x>,<hr_y>,<hr_type:A|F|V|U|C>[,<back>,<amplitude>,<period>];... (flags are 0 or 1, tracks separated by |, F=Float, V=X/Y/Z, C=R/G/B/A, E=semicolon-separated event times). For blueprint.library_input/library_parameter use exactly {library.field: typed PortId/FieldId text, library.value: exact scalar, typed behavior AuthorValue object, or Null to reset}. Field identity must belong to this function. For blueprint.library_context use Null, exactly {library.binding: existing LocalTarget BindingId text}, or exactly {library.import: existing UI Resource public Number Property ImportId text}; the owning definition and host validate the complete retained declaration.",
                ),
                schema: ValueSchemaSource {
                    kind: None,
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.node_delete",
        label: "删除节点",
        description: None,
        parameters: &[],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.nodes_move",
        label: "移动选中节点",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.nodes",
                label: "节点",
                description: Some("1..=4096 current node references in this document"),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::List),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: Some(&REF_SCHEMA),
                },
            },
            ParameterSource {
                name: "blueprint.positions",
                label: "目标坐标",
                description: Some(
                    "One [x,y] author position for each node reference; all targets validated before mutation",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::List),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: Some(&POINT_SCHEMA),
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.nodes_delete",
        label: "删除选中节点",
        description: None,
        parameters: &[ParameterSource {
            name: "blueprint.nodes",
            label: "节点",
            description: Some("1..=4096 current node references in this document"),
            schema: ValueSchemaSource {
                kind: Some(SemanticValueKind::List),
                required: true,
                minimum: None,
                maximum: None,
                allowed: &EMPTY_ALLOWED,
                item: Some(&REF_SCHEMA),
            },
        }],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.nodes_duplicate",
        label: "生成选中节点副本",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.nodes",
                label: "节点",
                description: Some("1..=4096 current node references in this document"),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::List),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: Some(&REF_SCHEMA),
                },
            },
            ParameterSource {
                name: "blueprint.offset_x",
                label: "X 偏移",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: Some(-1e7),
                    maximum: Some(1e7),
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.offset_y",
                label: "Y 偏移",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: Some(-1e7),
                    maximum: Some(1e7),
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.fragment_paste",
        label: "粘贴蓝图片段",
        description: None,
        parameters: &[
            ParameterSource {
                name: "blueprint.payload",
                label: "蓝图片段",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.offset_x",
                label: "X 偏移",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: Some(-1e7),
                    maximum: Some(1e7),
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
            ParameterSource {
                name: "blueprint.offset_y",
                label: "Y 偏移",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Number),
                    required: true,
                    minimum: Some(-1e7),
                    maximum: Some(1e7),
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            },
        ],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.pin_disconnect",
        label: "断开全部连接",
        description: None,
        parameters: &[],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
    ActionSource {
        operation: "blueprint.pin_connect",
        label: "连接到输入",
        description: Some(
            "Exec/Flow inputs accept multiple incoming wires. Each Exec/Flow output has one continuation: reconnecting replaces only that output's old wire. Data inputs accept one value: reconnecting replaces only that input's old wire; data outputs may fan out. Duplicate wires are idempotent. No implicit parallel fork or barrier/join is created.",
        ),
        parameters: &[ParameterSource {
            name: "blueprint.target_pin",
            label: "目标 Pin",
            description: None,
            schema: ValueSchemaSource {
                kind: Some(SemanticValueKind::Reference),
                required: true,
                minimum: None,
                maximum: None,
                allowed: &EMPTY_ALLOWED,
                item: None,
            },
        }],
        permission: Some("blueprint.edit_structure"),
        risk: ActionRisk::Reversible,
        reversible: true,
    },
];
pub(super) const PROPERTY_NAMES: &[SchemaValueSource<'static>; 28] = &[
    SchemaValueSource::Text("blueprint.title"),
    SchemaValueSource::Text("blueprint.enabled"),
    SchemaValueSource::Text("blueprint.width"),
    SchemaValueSource::Text("blueprint.height"),
    SchemaValueSource::Text("blueprint.value"),
    SchemaValueSource::Text("blueprint.text"),
    SchemaValueSource::Text("blueprint.print_to_screen"),
    SchemaValueSource::Text("blueprint.print_to_log"),
    SchemaValueSource::Text("blueprint.duration"),
    SchemaValueSource::Text("blueprint.text_color"),
    SchemaValueSource::Text("blueprint.key"),
    SchemaValueSource::Text("blueprint.arguments"),
    SchemaValueSource::Text("blueprint.symbol"),
    SchemaValueSource::Text("blueprint.host_signature"),
    SchemaValueSource::Text("blueprint.conversion_type"),
    SchemaValueSource::Text("blueprint.comparison"),
    SchemaValueSource::Text("blueprint.receiver_event"),
    SchemaValueSource::Text("blueprint.collection_type"),
    SchemaValueSource::Text("blueprint.collection_field"),
    SchemaValueSource::Text("blueprint.collection_variant"),
    SchemaValueSource::Text("blueprint.collection_body"),
    SchemaValueSource::Text("blueprint.collection_count"),
    SchemaValueSource::Text("blueprint.flow_outputs"),
    SchemaValueSource::Text("blueprint.math_expression"),
    SchemaValueSource::Text("blueprint.timeline"),
    SchemaValueSource::Text("blueprint.library_input"),
    SchemaValueSource::Text("blueprint.library_parameter"),
    SchemaValueSource::Text("blueprint.library_context"),
];
pub(super) const PROJECT_CREATE_PARAMS: &[ParameterSource<'static>] = &[
    ParameterSource {
        schema: ValueSchemaSource {
            allowed: &NODE_KIND_VALUES,
            ..RAW_ACTIONS[2].parameters[0].schema
        },
        ..RAW_ACTIONS[2].parameters[0]
    },
    RAW_ACTIONS[2].parameters[1],
    RAW_ACTIONS[2].parameters[2],
];
pub(super) const PROJECT_PROPERTY_PARAMS: &[ParameterSource<'static>] = &[
    ParameterSource {
        schema: ValueSchemaSource {
            allowed: PROPERTY_NAMES,
            ..RAW_ACTIONS[9].parameters[0].schema
        },
        ..RAW_ACTIONS[9].parameters[0]
    },
    RAW_ACTIONS[9].parameters[1],
];
pub(super) const fn project_action(
    mut action: ActionSource<'static>,
    parameters: &'static [ParameterSource<'static>],
) -> ActionSource<'static> {
    action.permission = Some("project.domain.edit");
    if action.description.is_none() {
        action.description = Some(
            "Current document references are required; node/port existence, template property types and graph validity are checked during preparation.",
        );
    }
    action.parameters = parameters;
    action
}
pub(super) const PROJECT_OPERATIONS: &[OperationSource<'static>] = &[
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[6], RAW_ACTIONS[6].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.node"],
        action: project_action(RAW_ACTIONS[8], RAW_ACTIONS[8].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.node"],
        action: project_action(RAW_ACTIONS[7], RAW_ACTIONS[7].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[1], RAW_ACTIONS[1].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[0], RAW_ACTIONS[0].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[2], PROJECT_CREATE_PARAMS),
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[11], RAW_ACTIONS[11].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[12], RAW_ACTIONS[12].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[13], RAW_ACTIONS[13].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: project_action(RAW_ACTIONS[14], RAW_ACTIONS[14].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.node"],
        action: project_action(RAW_ACTIONS[4], RAW_ACTIONS[4].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.node"],
        action: project_action(RAW_ACTIONS[5], RAW_ACTIONS[5].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.node"],
        action: project_action(RAW_ACTIONS[9], PROJECT_PROPERTY_PARAMS),
    },
    OperationSource {
        target_kinds: &["blueprint.node"],
        action: project_action(RAW_ACTIONS[10], RAW_ACTIONS[10].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.pin"],
        action: project_action(RAW_ACTIONS[16], RAW_ACTIONS[16].parameters),
    },
    OperationSource {
        target_kinds: &["blueprint.pin"],
        action: project_action(RAW_ACTIONS[15], RAW_ACTIONS[15].parameters),
    },
];
