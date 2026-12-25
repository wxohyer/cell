use cell_project::{ProjectCommandError, ProjectDomainPreparationBudget, ProjectDomainSchema};
use cell_semantics::{SemanticValueKind, SemanticValueKind::*};

struct Parameter {
    key: &'static str,
    kind: Option<SemanticValueKind>,
    required: bool,
    description: &'static str,
    minimum: Option<f64>,
}
struct Operation {
    key: &'static str,
    targets: &'static [&'static str],
    description: &'static str,
    parameters: &'static [Parameter],
}
const fn p(
    key: &'static str,
    kind: Option<SemanticValueKind>,
    required: bool,
    description: &'static str,
) -> Parameter {
    Parameter {
        key,
        kind,
        required,
        description,
        minimum: None,
    }
}
const fn index() -> Parameter {
    Parameter {
        key: "ui.index",
        kind: Some(Integer),
        required: true,
        description: "Nonnegative absolute sibling index",
        minimum: Some(0.0),
    }
}
const fn op(
    key: &'static str,
    targets: &'static [&'static str],
    description: &'static str,
    parameters: &'static [Parameter],
) -> Operation {
    Operation {
        key,
        targets,
        description,
        parameters,
    }
}
const WIDGET: &[&str] = &["ui.widget"];
const OPERATIONS: &[Operation] = &[
    op(
        "ui.stylesheet_set",
        WIDGET,
        "Replace local author CSS through full current UI validation; resource URLs/imports require a resource transaction.",
        &[p(
            "ui.stylesheet",
            Some(Text),
            true,
            "Complete local CSS text",
        )],
    ),
    op(
        "ui.plot_curve_create",
        WIDGET,
        "Create one Plot curve from the current behavior function; the original Project command allocates its stable series identity.",
        &[p(
            "ui.curve",
            Some(Object),
            true,
            "PlotCurveBinding object with ui.-prefixed keys (omit ui.id): ui.function (FunctionId text), ui.x (input PortId text), ui.y (output PortId text), optional ui.valid (bool PortId text or null), ui.label (Text), ui.color (RGBA float list [r,g,b,a]), optional ui.domain ([min, max] or null), optional ui.stroke_width (Number 0.5..=12.0 or null), optional ui.line_style (\"solid\"|\"dashed\"|\"dotted\"), ui.parameters (List of {ui.port, ui.variable} or {ui.map_entries: [{ui.key, ui.value}]} or {})",
        )],
    ),
    op(
        "ui.plot_curve_set",
        WIDGET,
        "Atomically add or replace one stable Plot series binding to the current behavior function. Exact typed IDs and parameter mapping are validated; expected revision required.",
        &[p(
            "ui.curve",
            Some(Object),
            true,
            "PlotCurveBinding DTO with ui.-prefixed keys: ui.id (PlotSeriesId text), ui.function (FunctionId text), ui.x (input PortId text), ui.y (output PortId text), optional ui.valid (bool PortId text or null), ui.label (Text), ui.color (RGBA float list [r,g,b,a]), optional ui.domain ([min, max] or null), optional ui.stroke_width (Number 0.5..=12.0 or null), optional ui.line_style (\"solid\"|\"dashed\"|\"dotted\"), ui.parameters (List of {ui.port, ui.variable} or {ui.map_entries: [{ui.key, ui.value}]} or {})",
        )],
    ),
    op(
        "ui.plot_curve_remove",
        WIDGET,
        "Remove a declared series from this Plot in one transaction; expected revision required.",
        &[p(
            "ui.series",
            Some(Text),
            true,
            "Canonical stable PlotSeriesId belonging to the target Plot",
        )],
    ),
    op(
        "ui.property_binding_set",
        WIDGET,
        "Declaratively bind one UI widget property (text, value, visible, enabled, class) to an inline Blueprint variable or zero-argument pure function.",
        &[p(
            "ui.binding",
            Some(Object),
            true,
            "UiPropertyBinding DTO: {version: 1, id: \"uibind:...\", target: \"uinode:...\", property: \"text\"|\"value\"|\"visible\"|\"enabled\"|\"class\", behavior_slot: \"bpslot:...\", definition: \"bpdef:...\", source: {kind: \"variable\", variable: \"bpvar:...\"} | {kind: \"pure_function\", function: \"bpexport:...\", output: \"bpport:...\"}, format?: \"%.2f\"}",
        )],
    ),
    op(
        "ui.property_binding_remove",
        WIDGET,
        "Remove a declared UI property binding from the target widget by UiPropertyBindingId or property name.",
        &[p(
            "ui.binding",
            Some(Text),
            true,
            "UiPropertyBindingId (uibind:...) or property name (text|value|visible|enabled|class)",
        )],
    ),
    op(
        "ui.widget_create",
        WIDGET,
        "Add a child to a container. ui.widget_kind uses the supported widget type name.",
        &[
            p(
                "ui.widget_kind",
                Some(Text),
                true,
                "Canonical author Palette tag or compatible lowercase/underscore alias",
            ),
            p("ui.name", Some(Text), false, "Optional author name"),
            p(
                "ui.slot",
                Some(Object),
                false,
                "Current baseline-1 typed incoming Slot; omitted uses parent default",
            ),
        ],
    ),
    op(
        "ui.widget_replace_content",
        WIDGET,
        "Current baseline-1: atomically replace a Single/OptionalSingle content container's entire child subtree with a fresh Palette widget. Removed descendants appear in the full Diff and Undo restores them. New Single widgets receive an empty AnchorPanel. expected_revision required; ui.widget_kind and optional ui.name are the only parameters.",
        &[
            p(
                "ui.widget_kind",
                Some(Text),
                true,
                "Canonical author Palette tag or compatible lowercase/underscore alias",
            ),
            p("ui.name", Some(Text), false, "Optional unique author name"),
        ],
    ),
    op(
        "ui.widget_delete",
        WIDGET,
        "Delete non-root subtrees atomically, including overlapping selections.",
        &[p(
            "ui.nodes",
            Some(List),
            false,
            "Current baseline-1 optional list of full widget references; omitted deletes target",
        )],
    ),
    op(
        "ui.widget_reparent",
        WIDGET,
        "Move a non-root widget to a container in this asset; cycles are rejected.",
        &[
            p(
                "ui.parent",
                Some(Reference),
                true,
                "Current widget reference in this asset",
            ),
            index(),
            p(
                "ui.layout_policy",
                Some(Text),
                false,
                "Current baseline-1: preserve (default), reset, or explicit",
            ),
            p(
                "ui.slot",
                Some(Object),
                false,
                "Complete typed Slot for explicit reparent",
            ),
        ],
    ),
    op(
        "ui.widget_clone",
        WIDGET,
        "Current baseline-1: copy a non-root subtree immediately after it, generating fresh identities; Grid and Dock choose a free cell or region while retaining item layout and alignment.",
        &[],
    ),
    op(
        "ui.widget_paste",
        WIDGET,
        "Current baseline-1: insert an immutable UI fragment below a container in one transaction with fresh identities and unique names. Source CSS declarations are preserved per node; incompatible destination-only styles are rejected.",
        &[
            p(
                "ui.fragment",
                Some(Text),
                false,
                "Versioned LayoutFragment JSON (8 MiB maximum, 256 KiB for the entire document-project request); exclusive with ui.source",
            ),
            p(
                "ui.source",
                Some(Reference),
                false,
                "Current non-root source widget in this document; clone its subtree into the destination with fresh identities; exclusive with ui.fragment",
            ),
        ],
    ),
    op(
        "ui.widget_duplicate",
        WIDGET,
        "Current baseline-1: duplicate selected non-root subtrees in document order beside their sources, atomically. Overlapping descendants are included once; Grid/Dock allocate unoccupied placements. Optional ui.edits places each duplicated root at an explicit StoredSlot.",
        &[
            p(
                "ui.nodes",
                Some(List),
                false,
                "Full widget references from the current asset; omitted duplicates target; exclusive with ui.edits",
            ),
            p(
                "ui.edits",
                Some(List),
                false,
                "Optional nonempty list of objects containing ui.node full Reference and ui.slot to place each duplicated root atomically; exclusive with ui.nodes",
            ),
        ],
    ),
    op(
        "ui.widget_reorder",
        WIDGET,
        "Move a non-root widget to an absolute sibling index.",
        &[index()],
    ),
    op(
        "ui.property_set",
        WIDGET,
        "Set typed name/text/visible, or registered attribute.<key> listed in each widget query property ui.allowed_properties (types, parsed ranges, logical-pixel units and examples). Current baseline-1 placement uses ui.layout_set; arbitrary attribute.style, identity and layout bypass attributes are Unsupported.",
        &[
            p(
                "ui.property_name",
                Some(Text),
                true,
                "Typed author key; discover ui.allowed_properties on the target widget before selecting attribute.<key>",
            ),
            p(
                "ui.property_value",
                None,
                true,
                "Text, boolean or finite numeric value matching the property; attribute.* accepts null to remove an override",
            ),
        ],
    ),
    op(
        "ui.properties_set",
        WIDGET,
        crate::author_commands::PROPERTIES_SET_DESCRIPTION,
        &[p(
            "ui.edits",
            Some(List),
            true,
            "1..=256 objects: ui.node full Reference, ui.property_name Text, ui.property_value Text for name/text/attribute.*, Bool for visible, or Null only for attribute.* reset; encoded arguments <=64 KiB",
        )],
    ),
    op(
        "ui.layout_set",
        WIDGET,
        "Current baseline-1: atomically replace incoming typed Slot; expected_revision required.",
        &[
            p(
                "ui.slot",
                Some(Object),
                false,
                "Complete StoredSlot object (content, anchor, overlay, linear, grid, wrap, dock); exclusive with ui.edits",
            ),
            p(
                "ui.edits",
                Some(List),
                false,
                "Nonempty list of objects containing ui.node full Reference and ui.slot; atomic batch, exclusive with ui.slot",
            ),
        ],
    ),
    op(
        "ui.binding_set",
        WIDGET,
        "Set the widget's author-time binding property and path metadata. Note: runtime UI data binding (bind/bind-property) is currently disabled in RuntimeUiInstance and rejected at runtime; for interactive updates, use behavior.event_handler_ensure + behavior.graph_actions instead.",
        &[
            p("ui.binding_property", Some(Text), true, "Property"),
            p("ui.binding_path", Some(Text), true, "Binding path"),
        ],
    ),
    op(
        "behavior.extract_shared",
        &["behavior.attachment"],
        "Current UI: move an inline definition into a genuine Blueprint Library and replace only this owner's current source with Shared, retaining Slot identity. Invoke Project ExtractDomainArtifact (not ApplySemanticAction), one transaction; source graph refs map to the new Library. Bind resource kinds first. Saved owner baseline is retained.",
        &[],
    ),
    op(
        "ui.resource_instance_create",
        WIDGET,
        "Current UI: add a real referenced UI instance with a fresh persistent UiInstanceId; source body remains in its asset. Exact pins retained. No custom Factory tag bypass.",
        &[
            p(
                "ui.resource",
                Some(Object),
                true,
                "Strict ProjectDomainAssetReference with ui.asset, ui.expected_kind (custom ui) and ui.pinned_revision; discover available UI assets",
            ),
            p("ui.name", Some(Text), false, "Unique author name"),
            p(
                "ui.slot",
                Some(Object),
                false,
                "Typed incoming StoredSlot; omitted parent default",
            ),
        ],
    ),
    op(
        "ui.resource_instance_rebind",
        WIDGET,
        "Current UI: replace resource source with a fresh instance identity and empty constructor overrides. Detach caller contents first; no private child-tree copy.",
        &[p(
            "ui.resource",
            Some(Object),
            true,
            "Strict typed UI resource reference",
        )],
    ),
    op(
        "ui.constructor_property_set",
        WIDGET,
        "Current UI: set or reset a declared public constructor Property on the referenced UI endpoint; exact authorized declaration-source signature validates literal type/writability. Runtime handles cannot persist.",
        &[
            p(
                "ui.export",
                Some(Reference),
                true,
                "Full public Property reference of the referenced UI endpoint, discover its public signatures",
            ),
            p(
                "ui.value",
                None,
                true,
                "Typed ConstructorProperty object using ui.signature (actual public signature + declaration_source) and ui.value (AuthorValue); recursively prefix DTO fields ui.; Null removes override",
            ),
        ],
    ),
    op(
        "ui.public_slot_declare",
        WIDGET,
        "Current UI: declare the target builtin container as a public slot with fresh stable SlotId. Layout and cardinality derive from its actual registry contract. Single keeps a safe empty default panel and cannot bind it privately.",
        &[p("ui.name", Some(Text), true, "Unique public slot name")],
    ),
    op(
        "ui.public_slot_remove",
        WIDGET,
        "Current UI: remove a public slot declaration; Project relation checks reject dangling caller bindings.",
        &[p(
            "ui.public_slot",
            Some(Reference),
            true,
            "Full ui.public_slot reference in this document",
        )],
    ),
    op(
        "ui.slot_content_attach",
        WIDGET,
        "Current UI: move a caller-owned subtree into this ResourceInstance's declared public slot. The ChildLink remains sole ordered placement; target resource body is never flattened. Exact slot/cardinality validated against source.",
        &[
            p(
                "ui.public_slot",
                Some(Reference),
                true,
                "Full ui.public_slot reference of referenced UI asset",
            ),
            p(
                "ui.child",
                Some(Reference),
                true,
                "Existing caller subtree in current UI document",
            ),
            p(
                "ui.slot",
                Some(Object),
                true,
                "Complete StoredSlot matching the public slot's actual layout",
            ),
        ],
    ),
    op(
        "ui.slot_content_detach",
        WIDGET,
        "Current UI: move caller slot content back to a local builtin parent without changing its node identity.",
        &[
            p(
                "ui.parent",
                Some(Reference),
                true,
                "Builtin parent reference in this UI document",
            ),
            p(
                "ui.slot",
                Some(Object),
                true,
                "Complete StoredSlot for local parent",
            ),
        ],
    ),
];
struct UiDiscoverySchema {
    schema: ProjectDomainSchema,
    widget_action_bytes: u64,
}
static CATALOG: std::sync::OnceLock<UiDiscoverySchema> = std::sync::OnceLock::new();

pub(crate) fn schema_ref() -> &'static ProjectDomainSchema {
    &CATALOG.get_or_init(build).schema
}
pub(crate) fn schema() -> ProjectDomainSchema {
    schema_ref().clone()
}
/// Rich widget rows select a subset of the same immutable UI actions. The
/// allocation includes all their real parameters and generated palette choices.
pub(crate) fn widget_action_clone_upper() -> Result<u64, ProjectCommandError> {
    CATALOG
        .get()
        .map(|catalog| catalog.widget_action_bytes)
        .ok_or_else(|| {
            ProjectCommandError::new(
                cell_project::ProjectErrorCode::InvalidRequest,
                "UI discovery schema was not prepared",
            )
        })
}
fn build() -> UiDiscoverySchema {
    let choices =
        cell_ui_eui::with_author_registry(crate::layout_document::author_widget_kind_values);
    let operations = OPERATIONS
        .iter()
        .map(|o| {
            let parameters = o
                .parameters
                .iter()
                .map(|r| {
                    let mut value =
                        cell_project::domain_parameter(r.key, r.kind, r.required, r.description);
                    value.schema.minimum = r.minimum;
                    if r.key == "ui.widget_kind" {
                        value.schema.allowed = choices
                            .iter()
                            .cloned()
                            .map(cell_semantics::SemanticValue::Text)
                            .collect();
                    }
                    value
                })
                .collect();
            cell_project::domain_operation(o.key, o.targets, o.description, parameters)
        })
        .collect();
    let schema = ProjectDomainSchema {
        schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
        domain: "cell.ui".parse().unwrap(),
        operations,
    };
    // The product schema creates flat parameter contracts and only Text
    // choices for ui.widget_kind (see constructor above). Charge backing
    // Vec storage including collection growth and each actual owned string.
    let text = |s: &str| if s.is_empty() { 0 } else { s.len() as u64 + 32 };
    let mut bytes = 4
        * schema.operations.len() as u64
        * size_of::<cell_semantics::SemanticActionDescriptor>() as u64
        + 128;
    for op in &schema.operations {
        let action = &op.action;
        bytes += text(action.operation.as_str())
            + text(&action.label)
            + action.description.as_deref().map_or(0, text)
            + action
                .permission
                .as_ref()
                .map_or(0, |name| text(name.as_str()));
        bytes +=
            (action.parameters.len() * size_of::<cell_semantics::SemanticParameter>()) as u64 + 32;
        for p in &action.parameters {
            bytes += text(p.name.as_str())
                + text(&p.label)
                + p.description.as_deref().map_or(0, text)
                + (p.schema.allowed.len() * size_of::<cell_semantics::SemanticValue>()) as u64
                + 32;
            for choice in &p.schema.allowed {
                if let cell_semantics::SemanticValue::Text(value) = choice {
                    bytes += text(value);
                }
            }
        }
    }
    UiDiscoverySchema {
        schema,
        widget_action_bytes: bytes,
    }
}
/// Pay once for the actual code-owned catalog. Building one parser/schema is
/// independent of the number of UI documents and widgets. No candidate or row
/// is created before this reservation.
pub(crate) fn prepare(
    budget: &mut dyn ProjectDomainPreparationBudget,
) -> Result<(), ProjectCommandError> {
    if CATALOG.get().is_some() {
        return Ok(());
    }
    let mut retained = 256 + size_of::<UiDiscoverySchema>() as u64;
    let (tag_count, tag_bytes) = cell_ui_eui::with_author_registry(|r| {
        r.iter_descriptors()
            .fold((0u64, 0u64), |(n, b), v| (n + 1, b + v.tag.len() as u64))
    });
    // Canonical, lower-case and snake-case spellings plus Panel aliases.
    let aliases = 3 * tag_count + 4;
    let strings = 4 * tag_bytes + 64 + aliases * 64;
    for o in OPERATIONS {
        retained += size_of::<cell_project::ProjectDomainOperation>() as u64
            + 2 * o.key.len() as u64
            + o.description.len() as u64
            + 256;
        retained += o.targets.iter().map(|t| t.len() as u64 + 512).sum::<u64>();
        for r in o.parameters {
            retained += size_of::<cell_semantics::SemanticParameter>() as u64
                + 2 * r.key.len() as u64
                + r.description.len() as u64
                + 128;
            if r.key == "ui.widget_kind" {
                retained += strings + aliases * size_of::<cell_semantics::SemanticValue>() as u64;
            }
        }
    }
    let scratch = 3 * strings + aliases * (size_of::<String>() as u64 + 512);
    // After construction the same paid catalog is walked once to measure
    // the deep-cloned action subset returned in each rich widget row.
    budget.reserve(2 * retained + 2 * scratch, retained + scratch, retained)?;
    let _ = schema_ref();
    Ok(())
}
