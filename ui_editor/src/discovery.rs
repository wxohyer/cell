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
                        "canvas, panel, vbox, hbox, label, button, text_input or slider",
                    ),
                    p("ui.name", Some(Text), false, "Optional author name"),
                ],
            ),
            op(
                "ui.widget_delete",
                target,
                "Delete a non-root subtree.",
                vec![],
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
                ],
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
                "Set name/text/visible/x/y/width/height or attribute.<key>; value type must match.",
                vec![
                    p("ui.property_name", Some(Text), true, "Author property key"),
                    p(
                        "ui.property_value",
                        None,
                        true,
                        "Text, boolean or finite numeric value matching the property",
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
                parameter.schema.allowed = [
                    "canvas",
                    "panel",
                    "vbox",
                    "hbox",
                    "label",
                    "button",
                    "text_input",
                    "slider",
                ]
                .into_iter()
                .map(|value| cell_semantics::SemanticValue::Text(value.into()))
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
