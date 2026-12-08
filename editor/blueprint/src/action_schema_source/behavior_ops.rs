//! 嵌入行为（`BEHAVIOR_OPERATIONS`）静态动作定义目录。

use super::*;

const fn key_event_parameter(
    name: &'static str,
    kind: SemanticValueKind,
) -> ParameterSource<'static> {
    ParameterSource {
        name,
        label: name,
        description: None,
        schema: ValueSchemaSource {
            required: true,
            ..ValueSchemaSource::kind(kind)
        },
    }
}

pub(super) const BEHAVIOR_OPERATIONS: &[OperationSource<'static>] = &[
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: ActionSource {
            operation: "behavior.host_node_create",
            label: "behavior.host_node_create",
            description: Some(
                "UI getters optionally reuse behavior.binding (complete current local BindingRef) and behavior.source_node (complete same-graph GetBinding NodeRef; requires binding). A simultaneous behavior.target must identify exactly that binding target. Reuse adds only one query and edge; missing/foreign/private targets are rejected. Optional finite position_x/y must be supplied together. Original target-only and generic host node calls remain supported.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.operation",
                    label: "behavior.operation",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.transform_component",
                    label: "behavior.transform_component",
                    description: Some(
                        "Only scene.set_transform: preserve the other runtime components using GetTransform; requires behavior.target owner-local Entity. Omit for a full transform node.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("translation"),
                            SchemaValueSource::Text("rotation_euler_degrees"),
                            SchemaValueSource::Text("scale"),
                        ],
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.target",
                    label: "behavior.target",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.binding",
                    label: "behavior.binding",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.source_node",
                    label: "behavior.source_node",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "blueprint.position_x",
                    label: "blueprint.position_x",
                    description: Some(
                        "Finite canvas X; supply together with Y, absolute value <= 1000000",
                    ),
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
                    label: "blueprint.position_y",
                    description: Some(
                        "Finite canvas Y; supply together with X, absolute value <= 1000000",
                    ),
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
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["behavior.owner"],
        action: ActionSource {
            operation: "behavior.ensure",
            label: "behavior.ensure",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.function_create",
            label: "behavior.function_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.inputs",
                    label: "behavior.inputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.outputs",
                    label: "behavior.outputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.pure",
                    label: "behavior.pure",
                    description: Some("Pure Function, forbidden for Task"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Bool),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.visibility",
                    label: "behavior.visibility",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.task_create",
            label: "behavior.task_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.inputs",
                    label: "behavior.inputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.outputs",
                    label: "behavior.outputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.pure",
                    label: "behavior.pure",
                    description: Some("Pure Function, forbidden for Task"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Bool),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.visibility",
                    label: "behavior.visibility",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["behavior.owner"],
        action: ActionSource {
            operation: "behavior.remove",
            label: "behavior.remove",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: ActionSource {
            operation: "behavior.local_reference_create",
            label: "behavior.local_reference_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.target",
                    label: "behavior.target",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "blueprint.position_x",
                    label: "blueprint.position_x",
                    description: Some("Finite canvas X coordinate"),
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
                    label: "blueprint.position_y",
                    description: Some("Finite canvas Y coordinate"),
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
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.import_create",
            label: "behavior.import_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.binding",
                    label: "behavior.binding",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.signature",
                    label: "behavior.signature",
                    description: Some(
                        "Candidate signature: behavior.project/asset/definition/export typed Text IDs, behavior.kind property/command/function/event/task, behavior.inputs/outputs up to256 List of {behavior.id:PortId Text,behavior.name:Text,behavior.type:scalar Text or tagged nominal Object}, behavior.declaration_source optional complete project/asset/definition/pinned_revision, behavior.required_types trusted type contract List. Exact trusted source is validated at prepare/apply/save/reopen; this is not authority.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Object),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.import"],
        action: ActionSource {
            operation: "behavior.import_refresh",
            label: "behavior.import_refresh",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[ParameterSource {
                name: "behavior.signature",
                label: "behavior.signature",
                description: Some(
                    "Exact candidate signature, verified against the currently authorized source; connected stale pins require removal before refresh.",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Object),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            }],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.import"],
        action: ActionSource {
            operation: "behavior.import_remove",
            label: "behavior.import_remove",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["behavior.owner"],
        action: ActionSource {
            operation: "behavior.event_handler_ensure",
            label: "behavior.event_handler_ensure",
            description: Some(
                "Exactly one of behavior.host_event Text or behavior.event complete declared Event Reference is required. Host-event targets are validated by actual host capabilities; custom event references forbid behavior.target. Ensures one handler atomically; existing matching handler retains identity.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.host_event",
                    label: "behavior.host_event",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.target",
                    label: "behavior.target",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.event",
                    label: "behavior.event",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["behavior.owner"],
        action: ActionSource {
            operation: "behavior.event_handler_bind",
            label: "behavior.event_handler_bind",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.host_event",
                    label: "behavior.host_event",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.target",
                    label: "behavior.target",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.handler",
                    label: "behavior.handler",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.event",
                    label: "behavior.event",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.entry",
                    label: "behavior.entry",
                    description: Some(
                        "Complete document/path/kind identity in this owner and definition; no bare UUID aliases",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Reference),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.graph_create",
            label: "behavior.graph_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[ParameterSource {
                name: "behavior.name",
                label: "behavior.name",
                description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            }],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: ActionSource {
            operation: "behavior.graph_rename",
            label: "behavior.graph_rename",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[ParameterSource {
                name: "behavior.name",
                label: "behavior.name",
                description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            }],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: ActionSource {
            operation: "behavior.graph_delete",
            label: "behavior.graph_delete",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.variable_create",
            label: "behavior.variable_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.type",
                    label: "behavior.type",
                    description: Some(
                        "Scalar protocol name, or exact named/imported type value from authorized query. One tagged type is authority; no separate type_ref.",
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
                ParameterSource {
                    name: "behavior.value",
                    label: "behavior.value",
                    description: Some(
                        "Object keys behavior.kind and behavior.value: kind=boolean/integer/number/string/text/name/color/vector/binding/none/array/struct/enum; compound value Object has behavior.type (tagged named/imported type), array behavior.items List, struct behavior.fields List of {behavior.id:FieldId Text,behavior.value:nested AuthorValue}, enum behavior.variant:VariantId Text; bounded depth32/nodes16384; no nested Binding; value=Bool/Integer/Number/Text/4-number List/3-number List/typed BindingId Text/Null, respectively. Unknown keys and incompatible types are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Object),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.variable"],
        action: ActionSource {
            operation: "behavior.variable_set",
            label: "behavior.variable_set",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.type",
                    label: "behavior.type",
                    description: Some(
                        "Scalar protocol name, or exact named/imported type value from authorized query. One tagged type is authority; no separate type_ref.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.value",
                    label: "behavior.value",
                    description: Some(
                        "Object keys behavior.kind and behavior.value: kind=boolean/integer/number/string/text/name/color/vector/binding/none/array/struct/enum; compound value Object has behavior.type (tagged named/imported type), array behavior.items List, struct behavior.fields List of {behavior.id:FieldId Text,behavior.value:nested AuthorValue}, enum behavior.variant:VariantId Text; bounded depth32/nodes16384; no nested Binding; value=Bool/Integer/Number/Text/4-number List/3-number List/typed BindingId Text/Null, respectively. Unknown keys and incompatible types are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Object),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.variable"],
        action: ActionSource {
            operation: "behavior.variable_delete",
            label: "behavior.variable_delete",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.variable"],
        action: ActionSource {
            operation: "behavior.slot_initial_set",
            label: "behavior.slot_initial_set",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[ParameterSource {
                name: "behavior.value",
                label: "behavior.value",
                description: Some(
                    "Object keys behavior.kind and behavior.value: kind=boolean/integer/number/string/text/name/color/vector/binding/none/array/struct/enum; compound value Object has behavior.type (tagged named/imported type), array behavior.items List, struct behavior.fields List of {behavior.id:FieldId Text,behavior.value:nested AuthorValue}, enum behavior.variant:VariantId Text; bounded depth32/nodes16384; no nested Binding; value=Bool/Integer/Number/Text/4-number List/3-number List/typed BindingId Text/Null, respectively. Unknown keys and incompatible types are rejected.",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Object),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            }],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.variable"],
        action: ActionSource {
            operation: "behavior.slot_initial_remove",
            label: "behavior.slot_initial_remove",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.event_create",
            label: "behavior.event_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.inputs",
                    label: "behavior.inputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.event"],
        action: ActionSource {
            operation: "behavior.event_set",
            label: "behavior.event_set",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.inputs",
                    label: "behavior.inputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.event"],
        action: ActionSource {
            operation: "behavior.event_delete",
            label: "behavior.event_delete",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.interface_create",
            label: "behavior.interface_create",
            description: Some(
                "Property example: kind=property, variable=<complete VariableRef>, mode=read_write; omit both ports to let the server assign stable value input/output. read_only has one output only. interface_set with an explicit mode completes an existing empty Property in one transaction; explicit ports are never silently rewritten. Query behavior.public_signature (full Project/OwnerAsset/Definition/Export/Port identity) or behavior.public_reason before import. Command/Event/Function shape rules are in behavior.kind description. Function outputs need a matching Return. Incomplete interfaces remain saveable, query reports NotReady.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.pure",
                    label: "behavior.pure",
                    description: Some(
                        "Function only: data-demand call without external effects or suspension",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Bool),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.visibility",
                    label: "behavior.visibility",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.mode",
                    label: "behavior.mode",
                    description: Some(
                        "Property only. read_only generates one value output; read_write generates distinct value input/output of the bound variable type. New create defaults read_write only when a real variable is linked and neither inputs nor outputs argument was supplied. Explicit interface_set mode repairs an empty Property; it never overwrites explicit ports.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("read_only"),
                            SchemaValueSource::Text("read_write"),
                        ],
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.kind",
                    label: "behavior.kind",
                    description: Some(
                        "Property: link behavior.variable, exactly one output and optional matching input; mode can generate canonical fresh PortIds. Command: graph, optional input, no public output. Function: graph, optional input/output and matching Return. Event: link behavior.event; inputs match declared parameters, outputs empty. Function/Task support up to 256 stable typed inputs/outputs. Read behavior.public_signature or behavior.public_reason from Project query; never guess PortIds.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("property"),
                            SchemaValueSource::Text("command"),
                            SchemaValueSource::Text("event"),
                            SchemaValueSource::Text("function"),
                            SchemaValueSource::Text("task"),
                        ],
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.inputs",
                    label: "behavior.inputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.outputs",
                    label: "behavior.outputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.graph",
                    label: "behavior.graph",
                    description: Some(
                        "Complete in-owner definition reference, or explicit Null to clear a previous optional link. All other value kinds are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.variable",
                    label: "behavior.variable",
                    description: Some(
                        "Complete in-owner definition reference, or explicit Null to clear a previous optional link. All other value kinds are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.event",
                    label: "behavior.event",
                    description: Some(
                        "Complete in-owner definition reference, or explicit Null to clear a previous optional link. All other value kinds are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.interface"],
        action: ActionSource {
            operation: "behavior.interface_set",
            label: "behavior.interface_set",
            description: Some(
                "Property example: kind=property, variable=<complete VariableRef>, mode=read_write; omit both ports to let the server assign stable value input/output. read_only has one output only. interface_set with an explicit mode completes an existing empty Property in one transaction; explicit ports are never silently rewritten. Query behavior.public_signature (full Project/OwnerAsset/Definition/Export/Port identity) or behavior.public_reason before import. Command/Event/Function shape rules are in behavior.kind description. Function outputs need a matching Return. Incomplete interfaces remain saveable, query reports NotReady.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.pure",
                    label: "behavior.pure",
                    description: Some(
                        "Function only: data-demand call without external effects or suspension",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Bool),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.visibility",
                    label: "behavior.visibility",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.mode",
                    label: "behavior.mode",
                    description: Some(
                        "Property only. read_only generates one value output; read_write generates distinct value input/output of the bound variable type. New create defaults read_write only when a real variable is linked and neither inputs nor outputs argument was supplied. Explicit interface_set mode repairs an empty Property; it never overwrites explicit ports.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("read_only"),
                            SchemaValueSource::Text("read_write"),
                        ],
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.kind",
                    label: "behavior.kind",
                    description: Some(
                        "Property: link behavior.variable, exactly one output and optional matching input; mode can generate canonical fresh PortIds. Command: graph, optional input, no public output. Function: graph, optional input/output and matching Return. Event: link behavior.event; inputs match declared parameters, outputs empty. Function/Task support up to 256 stable typed inputs/outputs. Read behavior.public_signature or behavior.public_reason from Project query; never guess PortIds.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("property"),
                            SchemaValueSource::Text("command"),
                            SchemaValueSource::Text("event"),
                            SchemaValueSource::Text("function"),
                            SchemaValueSource::Text("task"),
                        ],
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.inputs",
                    label: "behavior.inputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.outputs",
                    label: "behavior.outputs",
                    description: Some(
                        "Up to 256 objects {behavior.name:Text,behavior.type:Text}; nonempty unique names, declared data types, behavior.port: optional complete existing port Reference preserves identity during rename; omitted ports reuse an unchanged current name or allocate a fresh identity.",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.graph",
                    label: "behavior.graph",
                    description: Some(
                        "Complete in-owner definition reference, or explicit Null to clear a previous optional link. All other value kinds are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.variable",
                    label: "behavior.variable",
                    description: Some(
                        "Complete in-owner definition reference, or explicit Null to clear a previous optional link. All other value kinds are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.event",
                    label: "behavior.event",
                    description: Some(
                        "Complete in-owner definition reference, or explicit Null to clear a previous optional link. All other value kinds are rejected.",
                    ),
                    schema: ValueSchemaSource {
                        kind: None,
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.interface"],
        action: ActionSource {
            operation: "behavior.interface_delete",
            label: "behavior.interface_delete",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.binding_create",
            label: "behavior.binding_create",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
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
                    name: "behavior.kind",
                    label: "behavior.kind",
                    description: Some("Nonempty bounded UTF-8 text, max 1024 bytes"),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("resource"),
                            SchemaValueSource::Text("local_target"),
                        ],
                        item: None,
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.binding"],
        action: ActionSource {
            operation: "behavior.binding_remove",
            label: "behavior.binding_remove",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.binding"],
        action: ActionSource {
            operation: "behavior.resource_bind",
            label: "behavior.resource_bind",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[ParameterSource {
                name: "behavior.resource",
                label: "behavior.resource",
                description: Some(
                    "Object {behavior.asset:typed AssetId Text,behavior.expected_kind:Text?,behavior.pinned_revision:typed AssetRevisionId Text?}; kinds binary/blueprint/ui/scene/prefab/animation/model/material/texture/cell.effect/gaussian-splat. Project verifies exact revision ownership and authorization.",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Object),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            }],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.binding"],
        action: ActionSource {
            operation: "behavior.local_bind",
            label: "behavior.local_bind",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[ParameterSource {
                name: "behavior.target",
                label: "behavior.target",
                description: Some(
                    "Complete live owner-local SemanticRef validated by the registered host",
                ),
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Reference),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &EMPTY_ALLOWED,
                    item: None,
                },
            }],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.handler"],
        action: ActionSource {
            operation: "behavior.handler_remove",
            label: "behavior.handler_remove",
            description: Some(
                "Atomic owner-document behavior edit; frozen author revision required. Host capabilities verified by domain. No runtime writes.",
            ),
            parameters: &[],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: ActionSource {
            operation: "behavior.graph_actions",
            label: "批量构造当前图",
            description: Some(
                "One original Project command, one complete current graph. 1..1024 ordinary node/property/wire action intents; local aliases resolve only current nodes/Pins in this graph. No GraphData, NodeData, document bytes or nested batches. Arguments bounded to 256 KiB by confirmed source scope.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.actions",
                    label: "动作",
                    description: Some(
                        "List of operation/arguments, optional complete target or local node alias, optional newly-created node alias",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
                ParameterSource {
                    name: "behavior.aliases",
                    label: "现有节点别名",
                    description: Some(
                        "Optional list of alias/complete current node Reference pairs",
                    ),
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::List),
                        required: false,
                        minimum: None,
                        maximum: None,
                        allowed: &EMPTY_ALLOWED,
                        item: Some(&OBJECT_SCHEMA),
                    },
                },
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
];

pub(super) const PROGRAM_INPUT_OPERATIONS: &[OperationSource<'static>] = &[
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: ActionSource {
            operation: crate::INPUT_EVENT_CREATE_ACTION,
            label: "创建输入事件",
            description: Some(
                "Create a keyboard or mouse event with Pressed, Released, and Key outputs on the main event canvas of a standalone Blueprint.",
            ),
            parameters: &[
                key_event_parameter("blueprint.input_key", SemanticValueKind::Text),
                key_event_parameter("blueprint.position_x", SemanticValueKind::Number),
                key_event_parameter("blueprint.position_y", SemanticValueKind::Number),
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: ActionSource {
            operation: "blueprint.key_event_create",
            label: "创建键鼠输入事件",
            description: Some(
                "Create a keyboard or mouse press/release handler on the main event canvas of a standalone Blueprint.",
            ),
            parameters: &[
                key_event_parameter("behavior.host_event", SemanticValueKind::Text),
                key_event_parameter("blueprint.position_x", SemanticValueKind::Number),
                key_event_parameter("blueprint.position_y", SemanticValueKind::Number),
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.node"],
        action: ActionSource {
            operation: "blueprint.key_event_set_input",
            label: "设置键鼠输入",
            description: Some(
                "Rebind the keyboard or mouse key while preserving phases and pin connections.",
            ),
            parameters: &[key_event_parameter(
                "blueprint.input_key",
                SemanticValueKind::Text,
            )],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.node"],
        action: ActionSource {
            operation: crate::KEY_EVENT_SET_MODIFIERS_ACTION,
            label: "设置键鼠修饰键",
            description: Some(
                "Set the exact Command, Control, Alt and Shift combination for a standalone Blueprint keyboard or mouse handler.",
            ),
            parameters: &[
                key_event_parameter(
                    crate::author_commands::KEY_EVENT_MODIFIER_ARGUMENTS[0],
                    SemanticValueKind::Bool,
                ),
                key_event_parameter(
                    crate::author_commands::KEY_EVENT_MODIFIER_ARGUMENTS[1],
                    SemanticValueKind::Bool,
                ),
                key_event_parameter(
                    crate::author_commands::KEY_EVENT_MODIFIER_ARGUMENTS[2],
                    SemanticValueKind::Bool,
                ),
                key_event_parameter(
                    crate::author_commands::KEY_EVENT_MODIFIER_ARGUMENTS[3],
                    SemanticValueKind::Bool,
                ),
            ],
            permission: Some("project.domain.edit"),
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
];
