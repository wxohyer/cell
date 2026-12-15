use super::*;
thread_local! {
    static LIBRARY_ERROR_MODE_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-library-error-mode", 1,
        include_str!("../../ui/inspector_library_error_mode_row.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("valid Blueprint library error mode field");
    static LIBRARY_VALUE_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-library-value", 1,
        include_str!("../../ui/inspector_library_value_row.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("valid Blueprint library value field");
    static LIBRARY_TEXT_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-library-text", 1,
        include_str!("../../ui/inspector_library_text_row.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("valid Blueprint library text field");
    static LIBRARY_BOOLEAN_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-library-boolean", 1,
        include_str!("../../ui/inspector_library_boolean_row.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("valid Blueprint library boolean field");
    static COLOR_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-color", 1,
        include_str!("../../ui/inspector_color_row.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("valid Blueprint color field");
    static ACTION_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-action", 1,
        include_str!("../../ui/inspector_action_row.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("有效的蓝图引脚操作控件");
    static FORMULA_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-formula", 1,
        include_str!("../../ui/inspector_formula_row.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("valid Blueprint formula field");
    static TEXT_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-text", 1,
        include_str!("../../ui/inspector_text_row.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("valid Blueprint text field");
    static NUMBER_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-number", 1,
        include_str!("../../ui/inspector_number_row.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("valid Blueprint number field");
    static GEOMETRY_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-geometry", 1,
        include_str!("../../ui/inspector_geometry_row.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("valid Blueprint geometry fields");
    static BOOLEAN_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-boolean", 1,
        include_str!("../../ui/inspector_boolean_row.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("valid Blueprint boolean field");
    static CHOICE_ROW: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "inspector-choice", 1,
        include_str!("../../ui/inspector_choice_row.eui.xml"),
        crate::INSPECTOR_STYLES,
    ).expect("valid Blueprint choice field");
}

fn variant(kind: FieldEditorKind) -> &'static str {
    match kind {
        FieldEditorKind::Action => "action-v1",
        FieldEditorKind::Color => "color-v1",
        FieldEditorKind::Boolean => "boolean-v1",
        FieldEditorKind::Choice => "choice-v1",
        FieldEditorKind::Reference => "reference-v1",
        FieldEditorKind::ReadOnly => "readonly-v1",
        _ => "text-v1",
    }
}

pub(super) fn field_variant(field: Field, kind: FieldEditorKind) -> &'static str {
    if field == Field::LibraryErrorMode {
        "library-error-mode-v1"
    } else if field == Field::PrintDuration || field.is_geometry() {
        "number-v1"
    } else if matches!(field, Field::LibraryInput(_) | Field::LibraryParameter(_)) {
        if kind == FieldEditorKind::AuthorValue {
            "library-value-v1"
        } else if kind == FieldEditorKind::Boolean {
            "library-boolean-v1"
        } else {
            "library-text-v1"
        }
    } else {
        variant(kind)
    }
}

pub(super) fn build(
    key: &Key,
    theme: &eui::Theme,
) -> Result<InspectorRow<TemplateInstance>, DeclarativeError> {
    let mut factories = eui::WidgetFactoryRegistry::new();
    eui_components::inspector::register_row_factory(&mut factories)?;
    let components = match key.field.as_str() {
        field if field == Field::X.key() => Some(["x", "y"]),
        field if field == Field::Width.key() => Some(["w", "h"]),
        _ => None,
    };
    let template = match key.variant.as_str() {
        "library-error-mode-v1" => &LIBRARY_ERROR_MODE_ROW,
        "library-value-v1" => &LIBRARY_VALUE_ROW,
        "library-text-v1" => &LIBRARY_TEXT_ROW,
        "library-boolean-v1" => &LIBRARY_BOOLEAN_ROW,
        "action-v1" => &ACTION_ROW,
        "color-v1" => &COLOR_ROW,
        "boolean-v1" => &BOOLEAN_ROW,
        "number-v1" if components.is_some() => &GEOMETRY_ROW,
        "number-v1" => &NUMBER_ROW,
        "choice-v1" | "reference-v1" => &CHOICE_ROW,
        "text-v1" if key.field == Field::MathExpression.key() => &FORMULA_ROW,
        _ => &TEXT_ROW,
    };
    let mut instance = template.with(|row| row.instantiate(&factories, theme))?;
    if let Some(components) = components {
        let caption = instance.id("blueprint-row-label").unwrap();
        let inputs = ["blueprint-row-number", "blueprint-row-number-second"]
            .map(|name| instance.id(name).unwrap());
        instance.with_unmounted_root_mut(|root| {
            let mut label = None;
            visit_widget(root, caption, &mut |widget| {
                label = Some(
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::Label>()
                        .unwrap()
                        .field_label(),
                );
            });
            let label = label.expect("geometry caption");
            for (id, axis) in inputs.into_iter().zip(components) {
                visit_widget(root, id, &mut |widget| {
                    widget.set_field_label(label.clone().with_component(axis));
                    widget
                        .as_any_mut()
                        .downcast_mut::<eui::InputNumber>()
                        .unwrap()
                        .set_prefix(axis);
                });
            }
        });
    }
    let ids = instance
        .output()
        .source_widgets()
        .values()
        .copied()
        .collect::<Vec<_>>();
    Ok(InspectorRow::new(instance.take_root(), ids, instance))
}

fn visit_widget(
    widget: &mut dyn eui::Widget,
    id: WidgetId,
    update: &mut impl FnMut(&mut dyn eui::Widget),
) {
    if widget.id() == id {
        update(widget);
    } else {
        widget.visit_children_mut(&mut |child| visit_widget(child, id, update));
    }
}
