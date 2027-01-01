use super::*;
use eui_components::inspector::InspectorRow;

thread_local! {
    static FORMULA: ParsedTemplate = ParsedTemplate::parse(
        "ui", "formula", 1,
        include_str!("../../ui/inspector_formula_row.eui.xml"),
        eui_components::inspector_styles!(include_str!("../../ui/inspector_row.eui.css"), include_str!("../../ui/inspector_formula.eui.css")),
    ).expect("valid UI formula Inspector template");
    static ATTRIBUTE_COLOR: ParsedTemplate = ParsedTemplate::parse(
        "ui", "attribute-color", 1,
        include_str!("../../ui/inspector_color_row.eui.xml"),
        eui_components::inspector_styles!(include_str!("../../ui/inspector_row.eui.css"), include_str!("../../ui/inspector_color.eui.css")),
    ).expect("valid UI color Inspector template");
    static ATTRIBUTE_TEXT: ParsedTemplate = parsed("attribute-text", include_str!("../../ui/inspector_attribute_text_row.eui.xml"));
    static ATTRIBUTE_CHOICE: ParsedTemplate = parsed("attribute-choice", include_str!("../../ui/inspector_attribute_choice_row.eui.xml"));
    static ATTRIBUTE_NUMBER: ParsedTemplate = parsed("attribute-number", include_str!("../../ui/inspector_attribute_number_row.eui.xml"));
    static ATTRIBUTE_SEGMENTED: ParsedTemplate = parsed("attribute-segmented", include_str!("../../ui/inspector_attribute_segmented_row.eui.xml"));
    static ATTRIBUTE_SLIDER: ParsedTemplate = parsed("attribute-slider", include_str!("../../ui/inspector_attribute_slider_row.eui.xml"));
    static ATTRIBUTE_BOOLEAN: ParsedTemplate = parsed("attribute-boolean", include_str!("../../ui/inspector_attribute_boolean_row.eui.xml"));
    static ATTRIBUTE_VECTOR: ParsedTemplate = parsed("attribute-vector", include_str!("../../ui/inspector_attribute_vector_row.eui.xml"));
    static ATTRIBUTE_VECTOR2: ParsedTemplate = parsed("attribute-vector2", include_str!("../../ui/inspector_attribute_vector2_row.eui.xml"));
    static ATTRIBUTE_ICON: ParsedTemplate = parsed("attribute-icon", include_str!("../../ui/inspector_attribute_icon_row.eui.xml"));
    static TEXT: ParsedTemplate = parsed("text", include_str!("../../ui/inspector_text_row.eui.xml"));
    static PADDING: ParsedTemplate = parsed("padding", include_str!("../../ui/inspector_padding_row.eui.xml"));
    static MARGIN_SUMMARY: ParsedTemplate = parsed("margin-summary", include_str!("../../ui/inspector_margin_summary.eui.xml"));
    static NUMBER: ParsedTemplate = parsed("number", include_str!("../../ui/inspector_text_row_number.eui.xml"));
    static PADDING_NUMBER: ParsedTemplate = parsed("padding-number", include_str!("../../ui/inspector_padding_row_number.eui.xml"));
    static BOOLEAN: ParsedTemplate = parsed("boolean", include_str!("../../ui/inspector_boolean_row.eui.xml"));
    static CHOICE: ParsedTemplate = parsed("choice", include_str!("../../ui/inspector_choice_row.eui.xml"));
    static ALIGNMENT: ParsedTemplate = parsed("alignment", include_str!("../../ui/inspector_alignment_row.eui.xml"));
    static ANCHOR: ParsedTemplate = parsed("anchor", include_str!("../../ui/inspector_anchor_row.eui.xml"));
    static LABEL: ParsedTemplate = parsed("label", include_str!("../../ui/inspector_label_row.eui.xml"));
    static EVENT: ParsedTemplate = parsed("event", include_str!("../../ui/inspector_event_row.eui.xml"));
    static TOGGLE: ParsedTemplate = parsed("toggle", include_str!("../../ui/inspector_toggle_row.eui.xml"));
}

fn parsed(name: &'static str, xml: &'static str) -> ParsedTemplate {
    ParsedTemplate::parse(
        "ui",
        name,
        1,
        xml,
        eui_components::inspector_styles!(include_str!("../../ui/inspector_row.eui.css")),
    )
    .expect("valid UI Inspector row template")
}

pub(super) fn build(
    key: &Key,
    theme: &eui::Theme,
) -> Result<InspectorRow<TemplateInstance>, DeclarativeError> {
    let mut factories = eui::WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut factories)?;
    let mut row = match key.variant.as_str() {
        "formula-v1" => FORMULA.with(|row| row.instantiate(&factories, &theme)),
        "color-v1" => ATTRIBUTE_COLOR.with(|row| row.instantiate(&factories, &theme)),
        "choice-v1" | "font-family-v1" if key.field.starts_with("attribute.") => {
            ATTRIBUTE_CHOICE.with(|row| row.instantiate(&factories, &theme))
        }
        "segmented-v1" => ATTRIBUTE_SEGMENTED.with(|row| row.instantiate(&factories, &theme)),
        "text-v1" if key.field.starts_with("attribute.") => {
            ATTRIBUTE_TEXT.with(|row| row.instantiate(&factories, &theme))
        }
        "slider-v1" => ATTRIBUTE_SLIDER.with(|row| row.instantiate(&factories, &theme)),
        "vector-v1" => ATTRIBUTE_VECTOR.with(|row| row.instantiate(&factories, &theme)),
        "vector2-v1" => ATTRIBUTE_VECTOR2.with(|row| row.instantiate(&factories, &theme)),
        "icon-v1" => ATTRIBUTE_ICON.with(|row| row.instantiate(&factories, &theme)),
        "boolean-v1" if key.field.starts_with("attribute.") => {
            ATTRIBUTE_BOOLEAN.with(|row| row.instantiate(&factories, &theme))
        }
        "boolean-v1" => BOOLEAN.with(|row| row.instantiate(&factories, &theme)),
        "choice-v1" | "font-family-v1" => CHOICE.with(|row| row.instantiate(&factories, &theme)),
        "alignment-v1" => ALIGNMENT.with(|row| row.instantiate(&factories, &theme)),
        "anchor-v1" => ANCHOR.with(|row| row.instantiate(&factories, &theme)),
        "event-v1" => EVENT.with(|row| row.instantiate(&factories, &theme)),
        "toggle-v1" => TOGGLE.with(|row| row.instantiate(&factories, &theme)),
        "label-v1" => LABEL.with(|row| row.instantiate(&factories, &theme)),
        "number-v1" if key.field.starts_with("slot.item.margin.") => {
            PADDING_NUMBER.with(|row| row.instantiate(&factories, theme))
        }
        "number-v1" if key.field.starts_with("attribute.") => {
            ATTRIBUTE_NUMBER.with(|row| row.instantiate(&factories, theme))
        }
        "number-v1" => NUMBER.with(|row| row.instantiate(&factories, theme)),
        _ if key.field == "slot.item.margin" => {
            MARGIN_SUMMARY.with(|row| row.instantiate(&factories, &theme))
        }
        _ if key.field.starts_with("slot.item.margin.") => {
            PADDING.with(|row| row.instantiate(&factories, &theme))
        }
        _ => TEXT.with(|row| row.instantiate(&factories, &theme)),
    }?;
    if key.variant == "number-v1" {
        let limits = match key.field.as_str() {
            "attribute.font-size" => (Some(6.), Some(256.), 1.),
            "container.columns" => (Some(1.), Some(65536.), 1.),
            "slot.grid.row" | "slot.grid.column" => (Some(0.), Some(f64::from(u16::MAX)), 1.),
            field
                if field.ends_with(".point.at")
                    || field.ends_with(".stretch.min")
                    || field.ends_with(".stretch.max")
                    || field.starts_with("slot.anchor.pivot.")
                    || field == "slot.linear.grow" =>
            {
                (None, None, 0.01)
            }
            _ => (None, None, 1.),
        };
        // attribute 行的 InputNumber 嵌在 SizeBox>AnchorPanel>SizeBox 之下，
        // 必须递归查找，否则 bounds/step 注入失效、保留 XML 写死值。
        row.with_unmounted_root_mut(|root| {
            root.visit_all_children_mut(&mut |child| {
                if let Some(input) = child.as_any_mut().downcast_mut::<eui::InputNumber>() {
                    input.set_bounds(limits.0, limits.1);
                    input.set_step(limits.2);
                }
            });
        });
    }
    let sources = row.output().source_widgets().values().copied().collect();
    Ok(InspectorRow::new(row.take_root(), sources, row))
}
