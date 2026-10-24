use super::*;

pub(super) fn standard_binding_value_from_action(
    _widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::widgets::UiAction,
) -> Option<UiValue> {
    use crate::widgets::{UiActionKind, UiActionValue, UiSelectionKey};

    if action.kind == UiActionKind::Cleared && property == BindingProperty::Text {
        return Some(UiValue::Text(String::new()));
    }
    match (property, action.kind, &action.value) {
        (
            BindingProperty::Value,
            UiActionKind::ValueChanged | UiActionKind::Incremented | UiActionKind::Decremented,
            UiActionValue::Number(value),
        ) => Some(UiValue::Number(*value)),
        (
            BindingProperty::Value,
            UiActionKind::ValueChanged,
            UiActionValue::Range { start, end },
        ) => Some(UiValue::Range {
            start: *start,
            end: *end,
        }),
        (BindingProperty::Checked, UiActionKind::ValueChanged, UiActionValue::Bool(value)) => {
            Some(UiValue::Bool(*value))
        }
        (
            BindingProperty::Selected,
            UiActionKind::SelectionChanged,
            UiActionValue::Index(index) | UiActionValue::Selection { index, .. },
        ) => Some(UiValue::Number(*index as f64)),
        (
            BindingProperty::Text,
            UiActionKind::ValueChanged | UiActionKind::Submitted,
            UiActionValue::Text(text),
        ) => Some(UiValue::Text(text.clone())),
        (
            BindingProperty::Text,
            UiActionKind::SelectionChanged,
            UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(value)),
                ..
            },
        ) => Some(UiValue::Text(value.clone())),
        (BindingProperty::Text, UiActionKind::ValueChanged, UiActionValue::Color { rgba, .. }) => {
            Some(UiValue::Text(format_bound_color(
                Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]),
            )))
        }
        _ => None,
    }
}

pub(super) fn time_picker_binding_value_from_action(
    widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::widgets::UiAction,
) -> Option<UiValue> {
    use crate::widgets::{UiActionKind, UiActionValue};
    if property != BindingProperty::Text {
        return None;
    }
    let picker = widget.as_any().downcast_ref::<TimePicker>()?;
    match (action.kind, &action.value) {
        (
            UiActionKind::ValueChanged,
            UiActionValue::Time {
                hour,
                minute,
                second,
            },
        ) => {
            let value = TimeValue::from_hms(*hour, *minute, *second)?;
            Some(UiValue::Text(picker.format_value_for_binding(value)))
        }
        (UiActionKind::ValueChanged, UiActionValue::None) | (UiActionKind::Cleared, _) => {
            Some(UiValue::Text(String::new()))
        }
        // TextInput's local edit/submit actions are not TimePicker confirmations.
        _ => None,
    }
}

pub(super) fn date_picker_binding_value_from_action(
    widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::widgets::UiAction,
) -> Option<UiValue> {
    if let (
        BindingProperty::Text,
        crate::widgets::UiActionKind::ValueChanged,
        crate::widgets::UiActionValue::Date { year, month, day },
    ) = (property, action.kind, &action.value)
    {
        let value = DateValue::from_ymd(*year, *month, *day)?;
        let picker = widget.as_any().downcast_ref::<DatePicker>()?;
        return Some(UiValue::Text(picker.format_value_for_binding(value)));
    }
    standard_binding_value_from_action(widget, property, action)
}

pub(super) fn apply_label_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Label>() else {
        return false;
    };
    if let UiValue::Number(number) = value {
        let before = widget.text().to_owned();
        widget.set_numeric_value(*number);
        return widget.text() != before;
    }
    let value = value.display_text();
    if widget.text() == value {
        return false;
    }
    widget.set_text(value);
    true
}

pub(super) fn apply_icon_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if !icon_binding_needs_apply(widget, property, value) {
        return false;
    }
    let (Some(widget), UiValue::Text(value)) = (widget.as_any_mut().downcast_mut::<Icon>(), value)
    else {
        return false;
    };
    let next = if value.is_empty() {
        None
    } else {
        let Ok(reference) = IconRef::parse(value) else {
            return false;
        };
        Some(reference)
    };
    // Clearing must also remove a legacy glyph/image/SVG source, whose icon_ref is None.
    widget.set_ref(next);
    true
}

fn icon_binding_needs_apply(
    widget: &dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::IconRef {
        return false;
    }
    let (Some(widget), UiValue::Text(value)) = (widget.as_any().downcast_ref::<Icon>(), value)
    else {
        return false;
    };
    if value.is_empty() {
        return widget.icon_ref().is_some()
            || !widget.symbol().is_empty()
            || widget.image().is_some()
            || widget.svg_icon().is_some();
    }
    widget.icon_ref().map(IconRef::as_str) != Some(value.as_str()) && IconRef::parse(value).is_ok()
}

fn validate_icon_binding(property: BindingProperty, value: &UiValue) -> Result<(), String> {
    if property != BindingProperty::IconRef {
        return Err("unsupported icon binding property".into());
    }
    let UiValue::Text(value) = value else {
        return Err("icon-ref requires a text key; use an empty string to clear it".into());
    };
    if value.is_empty() {
        return Ok(());
    }
    IconRef::parse(value).map(|_| ()).map_err(|_| {
        "icon-ref requires a valid namespaced key of at most 160 ASCII characters".into()
    })
}

pub(super) fn apply_text_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Text>() else {
        return false;
    };
    let value = value.display_text();
    if widget.content() == value {
        return false;
    }
    widget.set_content(value);
    true
}

fn math_formula_binding_needs_apply(
    widget: &dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(formula) = widget.as_any().downcast_ref::<crate::MathFormula>() else {
        return false;
    };
    match value {
        UiValue::Text(source) => !formula.text_matches(source),
        _ => !formula.invalid_text_type(),
    }
}

fn apply_math_formula_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if !math_formula_binding_needs_apply(widget, property, value) {
        return false;
    }
    let Some(formula) = widget.as_any_mut().downcast_mut::<crate::MathFormula>() else {
        return false;
    };
    match value {
        UiValue::Text(source) => formula.set_text(source),
        _ => formula.set_invalid_text_type(),
    }
    true
}

pub(super) fn apply_typography_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Typography>() else {
        return false;
    };
    let value = value.display_text();
    if widget.text_content() == value {
        return false;
    }
    widget.set_text(value);
    true
}

pub(super) fn apply_button_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Button>() else {
        return false;
    };
    let value = value.display_text();
    if widget.label() == value {
        return false;
    }
    widget.set_label(value);
    true
}

pub(super) fn apply_text_input_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<TextInput>() else {
        return false;
    };
    let value = value.display_text();
    if widget.text() == value {
        return false;
    }
    widget.set_text(value);
    true
}

pub(super) fn apply_auto_complete_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<AutoComplete>() else {
        return false;
    };
    let value = value.display_text();
    if widget.text() == value {
        return false;
    }
    widget.set_text(value);
    true
}

pub(super) fn apply_time_picker_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<TimePicker>() else {
        return false;
    };
    let text = value.display_text();
    let value = if text.is_empty() {
        None
    } else {
        let Some(value) = widget.parse_value_for_binding(&text) else {
            return false;
        };
        Some(value)
    };
    if widget.value() == value {
        return false;
    }
    widget.set_value(value);
    true
}

pub(super) fn apply_date_picker_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<DatePicker>() else {
        return false;
    };
    let text = value.display_text();
    let value = if text.trim().is_empty() {
        None
    } else if let Some(value) = widget.parse_text(&text) {
        Some(value)
    } else {
        return false;
    };
    if widget.value() == value {
        return false;
    }
    widget.set_value(value);
    true
}

pub(super) fn apply_select_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Select>() else {
        return false;
    };
    let text = value.display_text();
    let value = (!text.is_empty()).then_some(text.as_str());
    if widget.value() == value {
        return false;
    }
    widget.set_value(value);
    true
}

pub(super) fn apply_color_picker_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<ColorPicker>() else {
        return false;
    };
    let text = value.display_text();
    if widget.css_value() == text {
        return false;
    }
    // Invalid external input preserves the last valid color instead of clearing it.
    let before = widget.css_value();
    widget.set_css_value(&text).is_ok() && widget.css_value() != before
}

pub(super) fn apply_input_number_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Value {
        return false;
    }
    let Some(value) = value.as_number() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<InputNumber>() else {
        return false;
    };
    if (widget.value() - value).abs() <= f64::EPSILON {
        return false;
    }
    widget.set_value(value);
    true
}

pub(super) fn apply_slider_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Value {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<Slider>() else {
        return false;
    };
    if let UiValue::Range { start, end } = value {
        if !start.is_finite() || !end.is_finite() || start > end {
            return false;
        }
        let values = [*start as f32, *end as f32];
        if widget.range_values().is_none() || !values.iter().all(|v| v.is_finite()) {
            return false;
        }
        let before = widget.range_values();
        widget.set_range_values(values);
        return widget.range_values() != before;
    }
    let Some(value) = value
        .as_number()
        .map(|value| value as f32)
        .filter(|v| v.is_finite())
    else {
        return false;
    };
    if widget.range_values().is_some() || widget.value() == widget.normalize_value(value) {
        return false;
    }
    widget.set_value(value);
    true
}

pub(super) fn apply_badge_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Value {
        return false;
    }
    let Some(value) = value.as_number() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<Badge>() else {
        return false;
    };
    let value = value.max(0.0).round() as u64;
    if widget.count() == Some(value) {
        return false;
    }
    widget.set_count(value);
    true
}

pub(super) fn apply_progress_bar_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Value {
        return false;
    }
    let Some(value) = value.as_number() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<ProgressBar>() else {
        return false;
    };
    if (f64::from(widget.value()) - value).abs() <= f64::EPSILON {
        return false;
    }
    widget.set_value(value as f32);
    true
}

pub(super) fn apply_switch_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Checked {
        return false;
    }
    let Some(value) = value.as_bool() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<Switch>() else {
        return false;
    };
    if widget.checked() == value {
        return false;
    }
    widget.set_checked(value);
    true
}

pub(super) fn apply_checkbox_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Checked {
        return false;
    }
    let Some(value) = value.as_bool() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<Checkbox>() else {
        return false;
    };
    if widget.is_checked() == value {
        return false;
    }
    widget.set_checked(value);
    true
}

pub(super) fn apply_radio_button_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Checked {
        return false;
    }
    let Some(value) = value.as_bool() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<RadioButton>() else {
        return false;
    };
    if widget.is_selected() == value {
        return false;
    }
    widget.set_selected(value);
    true
}

pub(super) fn apply_segmented_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Selected {
        return false;
    }
    let Some(value) = value.as_number() else {
        return false;
    };
    let Some(widget) = widget.as_any_mut().downcast_mut::<SegmentedControl>() else {
        return false;
    };
    if !value.is_finite()
        || value < 0.0
        || value.fract() != 0.0
        || value >= widget.segments().len() as f64
    {
        return false;
    }
    let index = value as usize;
    let Some(segment) = widget.segments().get(index) else {
        return false;
    };
    let id = segment.id;
    if widget.selected() == Some(id) {
        return false;
    }
    widget.set_selected(id);
    true
}

pub(super) fn label_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_label_binding, standard_binding_value_from_action)
}

pub(super) fn icon_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new_in_place(apply_icon_binding, |_, _, _| None, icon_binding_needs_apply)
        .with_validator(validate_icon_binding)
}

pub(super) fn text_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_text_binding, standard_binding_value_from_action)
}

pub(super) fn math_formula_binding() -> WidgetBindingAdapter {
    // Invalid runtime values must consume the new input and clear the previous
    // formula. A validator would retain the old drawing and misrepresent it as
    // the new value. The widget owns its diagnostic and recovery state.
    WidgetBindingAdapter::new_in_place(
        apply_math_formula_binding,
        |_, _, _| None,
        math_formula_binding_needs_apply,
    )
}

pub(super) fn typography_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_typography_binding, standard_binding_value_from_action)
}

pub(super) fn button_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_button_binding, standard_binding_value_from_action)
}

pub(super) fn text_input_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_text_input_binding, standard_binding_value_from_action)
}

pub(super) fn auto_complete_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_auto_complete_binding,
        standard_binding_value_from_action,
    )
}

pub(super) fn time_picker_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_time_picker_binding,
        time_picker_binding_value_from_action,
    )
}

pub(super) fn date_picker_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_date_picker_binding,
        date_picker_binding_value_from_action,
    )
}

pub(super) fn select_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_select_binding, standard_binding_value_from_action)
}

pub(super) fn color_picker_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_color_picker_binding,
        color_picker_binding_value_from_action,
    )
}

fn color_picker_binding_value_from_action(
    widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::UiAction,
) -> Option<UiValue> {
    if property == BindingProperty::Text && action.kind == UiActionKind::EditCancelled {
        let text = match &action.value {
            crate::UiActionValue::Color { rgba, .. } => format_bound_color(
                Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3]),
            ),
            crate::UiActionValue::Text(value) => value.clone(),
            crate::UiActionValue::None => String::new(),
            _ => return None,
        };
        return Some(UiValue::Text(text));
    }
    standard_binding_value_from_action(widget, property, action)
}

pub(super) fn input_number_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_input_number_binding,
        standard_binding_value_from_action,
    )
}

pub(super) fn slider_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_slider_binding, slider_binding_value_from_action)
}

fn slider_binding_value_from_action(
    widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::UiAction,
) -> Option<UiValue> {
    if property == BindingProperty::Value && action.kind == crate::UiActionKind::EditCancelled {
        return match action.value {
            crate::UiActionValue::Number(value) => Some(UiValue::Number(value)),
            crate::UiActionValue::Range { start, end } => Some(UiValue::Range { start, end }),
            _ => None,
        };
    }
    standard_binding_value_from_action(widget, property, action)
}

pub(super) fn badge_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_badge_binding, standard_binding_value_from_action)
}

pub(super) fn progress_bar_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_progress_bar_binding,
        standard_binding_value_from_action,
    )
}

pub(super) fn switch_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_switch_binding, standard_binding_value_from_action)
}

pub(super) fn checkbox_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_checkbox_binding, standard_binding_value_from_action)
}

pub(super) fn radio_button_binding_value_from_action(
    _widget: &dyn Widget,
    property: BindingProperty,
    action: &crate::widgets::UiAction,
) -> Option<UiValue> {
    match (property, action.kind, &action.value) {
        (
            BindingProperty::Checked,
            UiActionKind::SelectionChanged,
            crate::widgets::UiActionValue::Bool(value),
        ) => Some(UiValue::Bool(*value)),
        _ => None,
    }
}

pub(super) fn radio_button_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(
        apply_radio_button_binding,
        radio_button_binding_value_from_action,
    )
}

pub(super) fn segmented_binding() -> WidgetBindingAdapter {
    WidgetBindingAdapter::new(apply_segmented_binding, standard_binding_value_from_action)
}

#[cfg(test)]
mod text_input_tests {
    use super::*;

    #[test]
    fn controlled_echo_preserves_selection_and_clipboard_revision() {
        let mut input = TextInput::new();
        input.set_text("A🔥中");
        input.set_max_length(Some(1));
        input
            .perform_semantics_action(
                input.id(),
                &crate::SemanticsAction::SetTextSelection {
                    anchor: 1,
                    focus: 5,
                },
            )
            .unwrap();
        let before = input.clipboard_snapshot().unwrap();
        assert!(!apply_text_input_binding(
            &mut input,
            BindingProperty::Text,
            &UiValue::Text("A🔥中".into())
        ));
        assert_eq!(input.selection_range(), Some(1..5));
        assert_eq!(
            input.clipboard_snapshot().unwrap().edit_revision,
            before.edit_revision
        );
        assert!(apply_text_input_binding(
            &mut input,
            BindingProperty::Text,
            &UiValue::Text("宿主完整值超过上限🔥".into())
        ));
        assert_eq!(input.text(), "宿主完整值超过上限🔥");
        assert!(input.selection_range().is_none());
        assert_ne!(
            input.clipboard_snapshot().unwrap().edit_revision,
            before.edit_revision
        );
    }
}
