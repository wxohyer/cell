use cell_project::{ProjectDomainSchema, domain_operation as op, domain_parameter as p};
use cell_semantics::SemanticValueKind::*;

pub(crate) fn schema() -> ProjectDomainSchema {
    let target = &["ui.widget"][..];
    let mut schema = ProjectDomainSchema {
        schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
        domain: "cell.ui".parse().unwrap(),
        operations: vec![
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
                        "Schema 3 typed incoming Slot; omitted uses parent default",
                    ),
                ],
            ),
            op(
                "ui.widget_replace_content",
                target,
                "Schema 3 only: atomically replace a Single/OptionalSingle content container's entire child subtree with a fresh Palette widget. Removed descendants appear in the full Diff and Undo restores them. New Single widgets receive an empty AnchorPanel. expected_revision required; ui.widget_kind and optional ui.name are the only parameters.",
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
                    "Schema 3 optional list of full widget references; omitted deletes target",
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
                        "Schema 3: preserve (default), reset, or explicit",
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
                "Schema 3 only: copy a non-root subtree immediately after it, generating fresh identities; Grid and Dock choose a free cell or region while retaining item layout and alignment.",
                vec![],
            ),
            op(
                "ui.widget_paste",
                target,
                "Schema 3: insert an immutable UI fragment below a container in one transaction with fresh identities and unique names. Source CSS declarations are preserved per node; incompatible destination-only styles are rejected.",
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
                        "Legacy current source widget reference in this document; exclusive with ui.fragment",
                    ),
                ],
            ),
            op(
                "ui.widget_duplicate",
                target,
                "Schema 3: duplicate selected non-root subtrees in document order beside their sources, atomically. Overlapping descendants are included once; Grid/Dock allocate unoccupied placements.",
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
                "Set typed name/text/visible, or registered attribute.<key> listed in each widget query property ui.allowed_properties (types, parsed ranges, logical-pixel units and examples). Schema 3/4 placement uses ui.layout_set; arbitrary attribute.style, identity and layout bypass attributes are Unsupported.",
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
                        "Text, boolean or finite numeric value matching the property; schema 3 attribute.* accepts null to remove an override",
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
                "Schema 3 only: atomically replace incoming typed Slot; expected_revision required.",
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
    for op in &mut schema.operations {
        for parameter in &mut op.action.parameters {
            if parameter.name.as_str() == "ui.widget_kind" {
                parameter.schema.allowed = crate::layout_document::author_widget_kind_values(
                    &eui::WidgetFactoryRegistry::default(),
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
