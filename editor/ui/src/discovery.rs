use cell_project::{ProjectDomainSchema, domain_operation as op, domain_parameter as p};
use cell_semantics::SemanticValueKind::*;

pub(crate) fn schema() -> ProjectDomainSchema {
    let target = &["ui.widget"][..];
    let mut schema = ProjectDomainSchema {
        schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
        domain: "cell.ui".parse().unwrap(),
        operations: vec![
            op(
                "ui.plot_curve_set",
                target,
                "Atomically add or replace one stable Plot series binding to the current behavior function. Exact typed IDs and parameter mapping are validated; expected revision required.",
                vec![p(
                    "ui.curve",
                    Some(Object),
                    true,
                    "Strict versioned PlotCurveBinding DTO with recursively ui.-prefixed keys; no callable values or runtime handles",
                )],
            ),
            op(
                "ui.plot_curve_remove",
                target,
                "Remove a declared series from this Plot in one transaction; expected revision required.",
                vec![p(
                    "ui.series",
                    Some(Text),
                    true,
                    "Canonical stable PlotSeriesId belonging to the target Plot",
                )],
            ),
            op(
                "ui.widget_create",
                target,
                "Add a child to a container. ui.widget_kind uses the supported widget type name.",
                vec![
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
                target,
                "Current baseline-1: atomically replace a Single/OptionalSingle content container's entire child subtree with a fresh Palette widget. Removed descendants appear in the full Diff and Undo restores them. New Single widgets receive an empty AnchorPanel. expected_revision required; ui.widget_kind and optional ui.name are the only parameters.",
                vec![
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
                target,
                "Delete non-root subtrees atomically, including overlapping selections.",
                vec![p(
                    "ui.nodes",
                    Some(List),
                    false,
                    "Current baseline-1 optional list of full widget references; omitted deletes target",
                )],
            ),
            op(
                "ui.widget_reparent",
                target,
                "Move a non-root widget to a container in this asset; cycles are rejected.",
                vec![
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
                target,
                "Current baseline-1: copy a non-root subtree immediately after it, generating fresh identities; Grid and Dock choose a free cell or region while retaining item layout and alignment.",
                vec![],
            ),
            op(
                "ui.widget_paste",
                target,
                "Current baseline-1: insert an immutable UI fragment below a container in one transaction with fresh identities and unique names. Source CSS declarations are preserved per node; incompatible destination-only styles are rejected.",
                vec![
                    p(
                        "ui.fragment",
                        Some(Text),
                        false,
                        "Versioned LayoutFragment JSON, at most 8 MiB; exclusive with ui.source",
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
                target,
                "Current baseline-1: duplicate selected non-root subtrees in document order beside their sources, atomically. Overlapping descendants are included once; Grid/Dock allocate unoccupied placements.",
                vec![p(
                    "ui.nodes",
                    Some(List),
                    false,
                    "Full widget references from the current asset; omitted duplicates target",
                )],
            ),
            op(
                "ui.widget_reorder",
                target,
                "Move a non-root widget to an absolute sibling index.",
                vec![index()],
            ),
            op(
                "ui.property_set",
                target,
                "Set typed name/text/visible, or registered attribute.<key> listed in each widget query property ui.allowed_properties (types, parsed ranges, logical-pixel units and examples). Current baseline-1 placement uses ui.layout_set; arbitrary attribute.style, identity and layout bypass attributes are Unsupported.",
                vec![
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
                target,
                crate::author_commands::PROPERTIES_SET_DESCRIPTION,
                vec![p(
                    "ui.edits",
                    Some(List),
                    true,
                    "1..=256 objects: ui.node full Reference, ui.property_name Text, ui.property_value Text for name/text/attribute.*, Bool for visible, or Null only for attribute.* reset; encoded arguments <=64 KiB",
                )],
            ),
            op(
                "ui.layout_set",
                target,
                "Current baseline-1: atomically replace incoming typed Slot; expected_revision required.",
                vec![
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
                target,
                "Set the widget's binding property and path.",
                vec![
                    p("ui.binding_property", Some(Text), true, "Property"),
                    p("ui.binding_path", Some(Text), true, "Binding path"),
                ],
            ),
        ],
    };
    schema.operations.extend([
        op("behavior.extract_shared",&["behavior.attachment"],"Current UI: move an inline definition into a genuine Blueprint Library and replace only this owner's current source with Shared, retaining Slot identity. Invoke Project ExtractDomainArtifact (not ApplySemanticAction), one transaction; source graph refs map to the new Library. Bind resource kinds first. Saved owner baseline is retained.",vec![]),
        op("ui.resource_instance_create",target,"Current UI: add a real referenced UI instance with a fresh persistent UiInstanceId; source body remains in its asset. Exact pins retained. No custom Factory tag bypass.",vec![p("ui.resource",Some(Object),true,"Strict ProjectDomainAssetReference with ui.asset, ui.expected_kind (custom ui) and ui.pinned_revision; discover available UI assets"),p("ui.name",Some(Text),false,"Unique author name"),p("ui.slot",Some(Object),false,"Typed incoming StoredSlot; omitted parent default")]),
        op("ui.resource_instance_rebind",target,"Current UI: replace resource source with a fresh instance identity and empty constructor overrides. Detach caller contents first; no private child-tree copy.",vec![p("ui.resource",Some(Object),true,"Strict typed UI resource reference")]),
        op("ui.constructor_property_set",target,"Current UI: set or reset a declared public constructor Property on the referenced UI endpoint; exact authorized declaration-source signature validates literal type/writability. Runtime handles cannot persist.",vec![p("ui.export",Some(Reference),true,"Full public Property reference of the referenced UI endpoint, discover its public signatures"),p("ui.value",None,true,"Typed ConstructorProperty object using ui.signature (actual public signature + declaration_source) and ui.value (AuthorValue); recursively prefix DTO fields ui.; Null removes override")]),
        op("ui.public_slot_declare",target,"Current UI: declare the target builtin container as a public slot with fresh stable SlotId. Layout and cardinality derive from its actual registry contract. Single keeps a safe empty default panel and cannot bind it privately.",vec![p("ui.name",Some(Text),true,"Unique public slot name")]),
        op("ui.public_slot_remove",target,"Current UI: remove a public slot declaration; Project relation checks reject dangling caller bindings.",vec![p("ui.public_slot",Some(Reference),true,"Full ui.public_slot reference in this document")]),
        op("ui.slot_content_attach",target,"Current UI: move a caller-owned subtree into this ResourceInstance's declared public slot. The ChildLink remains sole ordered placement; target resource body is never flattened. Exact slot/cardinality validated against source.",vec![p("ui.public_slot",Some(Reference),true,"Full ui.public_slot reference of referenced UI asset"),p("ui.child",Some(Reference),true,"Existing caller subtree in current UI document"),p("ui.slot",Some(Object),true,"Complete StoredSlot matching the public slot's actual layout")]),
        op("ui.slot_content_detach",target,"Current UI: move caller slot content back to a local builtin parent without changing its node identity.",vec![p("ui.parent",Some(Reference),true,"Builtin parent reference in this UI document"),p("ui.slot",Some(Object),true,"Complete StoredSlot for local parent")]),
    ]);
    for op in &mut schema.operations {
        for parameter in &mut op.action.parameters {
            if parameter.name.as_str() == "ui.widget_kind" {
                parameter.schema.allowed = crate::layout_document::author_widget_kind_values(
                    &cell_ui_eui::author_registry(),
                )
                .into_iter()
                .map(cell_semantics::SemanticValue::Text)
                .collect();
            }
        }
    }
    schema
}
fn index() -> cell_semantics::SemanticParameter {
    let mut p = p(
        "ui.index",
        Some(Integer),
        true,
        "Nonnegative absolute sibling index",
    );
    p.schema.minimum = Some(0.0);
    p
}
