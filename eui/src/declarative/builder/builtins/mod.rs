use super::*;

#[cfg(test)]
mod author_parameter_tests;
mod display;
mod inputs;
mod layout;
mod overlays_nav;
mod pickers;

#[cfg(feature = "descriptions")]
pub(super) use display::{DescriptionsParameters, descriptions_parameters};
pub(super) use inputs::{
    SegmentedParameters, SwitchParameters, segmented_parameters, switch_parameters,
    text_input_limit, validate_segmented_properties, validate_switch_properties,
    validate_text_input_properties,
};
pub(super) use layout::{SplitterParameters, splitter_parameters, validate_splitter_properties};
pub(super) use overlays_nav::validate_context_menu_properties;
#[cfg(feature = "time-picker")]
pub(super) use pickers::{
    time_picker_disabled_values, time_picker_placement, time_picker_status, time_picker_step,
    time_picker_value, validate_time_picker_properties,
};

fn strict_segmented_bool(
    value: Option<&str>,
    element: &UiElement,
    name: &str,
) -> Result<bool, DeclarativeError> {
    match value.map(str::trim) {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        _ => Err(build_error(
            element,
            format!("{name} must be true or false"),
        )),
    }
}

/// 检查外部条目文本的字节预算，保留原文本供后续语义解析。
fn bounded_segmented_text<'a>(
    text: &'a str,
    element: &UiElement,
    name: &str,
) -> Result<&'a str, DeclarativeError> {
    if text.len() > 1024 {
        return Err(build_error(
            element,
            format!("{name} exceeds 1024 UTF-8 bytes"),
        ));
    }
    Ok(text)
}

