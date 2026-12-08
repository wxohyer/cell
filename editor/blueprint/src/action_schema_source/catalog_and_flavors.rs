//! 局部/类型/库/附着动作目录与按 `ActionSchemaFlavor` 聚合的当前源入口。

use super::*;

pub(super) const LOCAL_OPERATIONS: &[OperationSource<'static>] = &[
    OperationSource {
        target_kinds: &["blueprint.graph"],
        action: ActionSource {
            operation: "behavior.local_create",
            description: Some(
                "Lexical variable in one graph only; each invocation frame resets its validated literal default. Binding and runtime references are forbidden.",
            ),
            ..BEHAVIOR_OPERATIONS[14].action
        },
    },
    OperationSource {
        target_kinds: &["blueprint.local"],
        action: ActionSource {
            operation: "behavior.local_set",
            description: Some(
                "Lexical variable in one graph only; each invocation frame resets its validated literal default. Binding and runtime references are forbidden.",
            ),
            ..BEHAVIOR_OPERATIONS[15].action
        },
    },
    OperationSource {
        target_kinds: &["blueprint.local"],
        action: ActionSource {
            operation: "behavior.local_delete",
            description: Some(
                "Lexical variable in one graph only; each invocation frame resets its validated literal default. Binding and runtime references are forbidden.",
            ),
            ..BEHAVIOR_OPERATIONS[16].action
        },
    },
];
pub(super) const TYPE_PARAMETERS: &[ParameterSource<'static>] = &[
    ParameterSource {
        name: "behavior.name",
        label: "behavior.name",
        description: Some("Bounded unique type name"),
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
        description: Some("array, struct, or enum"),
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
        name: "behavior.element",
        label: "behavior.element",
        description: Some(
            "Array element: scalar protocol name or named type value from trusted query; only local references in a type table",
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
        name: "behavior.max_items",
        label: "behavior.max_items",
        description: Some("Array capacity 1..4096"),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::Integer),
            required: false,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
    ParameterSource {
        name: "behavior.fields",
        label: "behavior.fields",
        description: Some(
            "Struct fields <=256. Object {behavior.name,behavior.type,behavior.field?:complete field Ref}. Existing field references preserve ID; omitted field allocates a fresh object.",
        ),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::List),
            required: false,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
    ParameterSource {
        name: "behavior.variants",
        label: "behavior.variants",
        description: Some(
            "Enum tags <=256. Object {behavior.name,behavior.variant?:complete variant Ref}; no payload.",
        ),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::List),
            required: false,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
];
pub(super) const TYPE_OPERATIONS: &[OperationSource<'static>] = &[
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.type_create",
            label: "behavior.type_create",
            description: Some(
                "Project transaction; recursive types, foreign table fields and stale references are rejected. Changing used signatures requires explicit rebind.",
            ),
            parameters: TYPE_PARAMETERS,
            permission: None,
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.type"],
        action: ActionSource {
            operation: "behavior.type_set",
            label: "behavior.type_set",
            description: Some(
                "Project transaction; recursive types, foreign table fields and stale references are rejected. Changing used signatures requires explicit rebind.",
            ),
            parameters: TYPE_PARAMETERS,
            permission: None,
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.type"],
        action: ActionSource {
            operation: "behavior.type_delete",
            label: "behavior.type_delete",
            description: Some(
                "Project transaction; recursive types, foreign table fields and stale references are rejected. Changing used signatures requires explicit rebind.",
            ),
            parameters: &[],
            permission: None,
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
];
pub(super) const LIBRARY_OPERATIONS: &[OperationSource<'static>] = &[
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.library_host_set",
            label: "behavior.library_host_set",
            description: Some(
                "One author transaction for abstract typed categories; no actual Widget/entity is owned by a Library. Removing referenced contracts is rejected.",
            ),
            parameters: &[ParameterSource {
                name: "behavior.kind",
                label: "behavior.kind",
                description: None,
                schema: ValueSchemaSource {
                    kind: Some(SemanticValueKind::Text),
                    required: true,
                    minimum: None,
                    maximum: None,
                    allowed: &[
                        SchemaValueSource::Text("utility"),
                        SchemaValueSource::Text("blueprint"),
                        SchemaValueSource::Text("ui"),
                        SchemaValueSource::Text("scene"),
                        SchemaValueSource::Text("prefab"),
                    ],
                    item: None,
                },
            }],
            permission: None,
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.definition"],
        action: ActionSource {
            operation: "behavior.library_requirement_create",
            label: "behavior.library_requirement_create",
            description: Some(
                "One author transaction for abstract typed categories; no actual Widget/entity is owned by a Library. Removing referenced contracts is rejected.",
            ),
            parameters: &[
                ParameterSource {
                    name: "behavior.name",
                    label: "behavior.name",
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
                    name: "behavior.kind",
                    label: "behavior.kind",
                    description: None,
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
                ParameterSource {
                    name: "behavior.category",
                    label: "behavior.category",
                    description: None,
                    schema: ValueSchemaSource {
                        kind: Some(SemanticValueKind::Text),
                        required: true,
                        minimum: None,
                        maximum: None,
                        allowed: &[
                            SchemaValueSource::Text("ui_instance"),
                            SchemaValueSource::Text("ui_widget"),
                            SchemaValueSource::Text("scene_instance"),
                            SchemaValueSource::Text("prefab_instance"),
                            SchemaValueSource::Text("entity"),
                            SchemaValueSource::Text("component"),
                            SchemaValueSource::Text("animator"),
                            SchemaValueSource::Text("blueprint"),
                            SchemaValueSource::Text("blueprint_library"),
                            SchemaValueSource::Text("ui"),
                            SchemaValueSource::Text("scene"),
                            SchemaValueSource::Text("prefab"),
                            SchemaValueSource::Text("model"),
                            SchemaValueSource::Text("material"),
                            SchemaValueSource::Text("texture"),
                            SchemaValueSource::Text("animation"),
                            SchemaValueSource::Text("effect"),
                            SchemaValueSource::Text("gaussian"),
                        ],
                        item: None,
                    },
                },
                ParameterSource {
                    name: "behavior.resource",
                    label: "behavior.resource",
                    description: None,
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
            permission: None,
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
    OperationSource {
        target_kinds: &["blueprint.binding"],
        action: ActionSource {
            operation: "behavior.library_requirement_remove",
            label: "behavior.library_requirement_remove",
            description: Some(
                "One author transaction for abstract typed categories; no actual Widget/entity is owned by a Library. Removing referenced contracts is rejected.",
            ),
            parameters: &[],
            permission: None,
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    },
];
pub(super) const SOURCE_PARAMETERS: &[ParameterSource<'static>] = &[
    BEHAVIOR_OPERATIONS[27].action.parameters[0],
    ParameterSource {
        name: "behavior.definition",
        label: "Library definition",
        description: Some("Complete actual Library definition reference"),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::Reference),
            required: true,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
    ParameterSource {
        name: "behavior.rebind",
        label: "behavior.rebind",
        description: Some(
            "Explicitly replace a previous different code declaration and allocate a fresh SlotId; otherwise only same-code declaration preserves its slot.",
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
        name: "behavior.targets",
        label: "behavior.targets",
        description: Some(
            "Up to4096 rows {behavior.binding:complete selected Library binding Ref,behavior.target:complete actual host local Ref}; unique bindings.",
        ),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::List),
            required: false,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
    ParameterSource {
        name: "behavior.resources",
        label: "behavior.resources",
        description: Some(
            "Rows {behavior.binding:complete selected Library binding Ref,behavior.resource:typed resource Object}; unique bindings.",
        ),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::List),
            required: false,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
    ParameterSource {
        name: "behavior.initial_values",
        label: "behavior.initial_values",
        description: Some(
            "Rows {behavior.variable:complete selected Library variable Ref,behavior.value:typed AuthorValue}; unique variable references.",
        ),
        schema: ValueSchemaSource {
            kind: Some(SemanticValueKind::List),
            required: false,
            minimum: None,
            maximum: None,
            allowed: &EMPTY_ALLOWED,
            item: None,
        },
    },
];
pub(super) const ATTACHMENT_EXTRA_OPERATIONS: &[OperationSource<'static>] = &[
    OperationSource {
        target_kinds: &["behavior.attachment"],
        action: ActionSource {
            operation: "behavior.extract_shared",
            label: "提取共享蓝图库",
            description: Some(
                "Project ExtractDomainArtifact only: atomically create one real Library and replace this Inline attachment with its exact Shared source. Ordinary ApplySemanticAction is rejected.",
            ),
            parameters: &[],
            ..BEHAVIOR_OPERATIONS[27].action
        },
    },
    OperationSource {
        target_kinds: &["behavior.owner", "behavior.attachment"],
        action: ActionSource {
            operation: "behavior.source_set",
            description: Some(
                "Select an authorized exact/current Blueprint Library; behavior.definition is its complete Definition SemanticRef. Existing slot configuration is preserved and must validate against the selected definition. No signature/body cache is accepted.",
            ),
            parameters: SOURCE_PARAMETERS,
            ..BEHAVIOR_OPERATIONS[27].action
        },
    },
];

pub(crate) fn raw_action_source(operation: &str) -> Option<ActionSource<'static>> {
    RAW_ACTIONS
        .iter()
        .find(|action| action.operation == operation)
        .copied()
}

// Prepared row schemas compare each immutable operation group's exact storage.
// A const slice may be promoted independently at different/inlined call sites;
// equal declarations therefore do not imply equal addresses. Store each view's
// slice values in one static allocation before exposing them to those guards.
// These are borrowed declarations only: no owning schema or heap cache is built.
pub(super) static PROJECT_SEGMENTS: [&[OperationSource<'static>]; 1] = [PROJECT_OPERATIONS];
pub(super) static BEHAVIOR_BASE_SEGMENTS: [&[OperationSource<'static>]; 2] =
    [PROJECT_OPERATIONS, BEHAVIOR_OPERATIONS];
pub(super) static BEHAVIOR_SEGMENTS: [&[OperationSource<'static>]; 4] = [
    PROJECT_OPERATIONS,
    BEHAVIOR_OPERATIONS,
    LOCAL_OPERATIONS,
    TYPE_OPERATIONS,
];
pub(super) static ATTACHMENT_SEGMENTS: [&[OperationSource<'static>]; 5] = [
    PROJECT_OPERATIONS,
    BEHAVIOR_OPERATIONS,
    LOCAL_OPERATIONS,
    TYPE_OPERATIONS,
    ATTACHMENT_EXTRA_OPERATIONS,
];
pub(super) static CURRENT_PROJECT_SEGMENTS: [&[OperationSource<'static>]; 6] = [
    PROJECT_OPERATIONS,
    BEHAVIOR_OPERATIONS,
    LOCAL_OPERATIONS,
    TYPE_OPERATIONS,
    ATTACHMENT_EXTRA_OPERATIONS,
    PROGRAM_INPUT_OPERATIONS,
];
pub(super) static LOCAL_SEGMENTS: [&[OperationSource<'static>]; 1] = [LOCAL_OPERATIONS];
pub(super) static TYPE_SEGMENTS: [&[OperationSource<'static>]; 1] = [TYPE_OPERATIONS];
pub(super) static LIBRARY_SEGMENTS: [&[OperationSource<'static>]; 1] = [LIBRARY_OPERATIONS];

pub(crate) fn current_source(flavor: ActionSchemaFlavor) -> ActionSchemaSource<'static> {
    let (namespace, domain, segments): (&str, &str, &[&[OperationSource<'static>]]) = match flavor {
        ActionSchemaFlavor::Project => (
            "cell.blueprint.actions.project",
            "cell.blueprint",
            &PROJECT_SEGMENTS,
        ),
        ActionSchemaFlavor::BehaviorBase => (
            "cell.blueprint.actions.behavior-base",
            "cell.blueprint",
            &BEHAVIOR_BASE_SEGMENTS,
        ),
        ActionSchemaFlavor::Behavior => (
            "cell.blueprint.actions.behavior",
            "cell.blueprint",
            &BEHAVIOR_SEGMENTS,
        ),
        ActionSchemaFlavor::Attachment => (
            "cell.blueprint.actions.attachment",
            "cell.blueprint",
            &ATTACHMENT_SEGMENTS,
        ),
        ActionSchemaFlavor::CurrentProject => (
            "cell.blueprint.actions.current-project",
            "cell.blueprint",
            &CURRENT_PROJECT_SEGMENTS,
        ),
        ActionSchemaFlavor::Local => (
            "cell.blueprint.actions.local",
            "cell.blueprint",
            &LOCAL_SEGMENTS,
        ),
        ActionSchemaFlavor::Types => (
            "cell.blueprint.actions.types",
            "cell.blueprint",
            &TYPE_SEGMENTS,
        ),
        ActionSchemaFlavor::Library => (
            "cell.blueprint.actions.library",
            "cell.blueprint_library",
            &LIBRARY_SEGMENTS,
        ),
        ActionSchemaFlavor::Custom => ("cell.blueprint.actions.custom", "cell.blueprint", &[]),
    };
    ActionSchemaSource {
        flavor,
        identity: SchemaSourceIdentity {
            namespace,
            generation: 1,
            schema: cell_semantics::SEMANTIC_SCHEMA_VERSION,
            rules: 1,
        },
        domain,
        segments,
    }
}

