//! 构建与原地主题更新共用的内置样式解析。
use super::*;

mod adapters;
mod display;
mod inputs;
mod layout_overlays;
mod pickers;
mod supported_fields;

pub(super) use adapters::adapter;
#[cfg(feature = "descriptions")]
pub(super) use display::apply_descriptions_style;
#[cfg(feature = "inspector")]
pub(super) use display::apply_inspector_style;
#[cfg(feature = "math-formula")]
pub(super) use display::apply_math_formula_style;
pub(super) use display::{
    apply_badge_ribbon_style, apply_badge_style, apply_divider_style, apply_icon_style,
    apply_image_style, apply_label_style, apply_list_view_style, apply_progress_bar_style,
    apply_text_style, apply_tooltip_style, apply_tree_view_style, apply_typography_style,
};
pub(super) use inputs::{
    apply_author_button_style, apply_auto_complete_style, apply_checkbox_style,
    apply_input_number_style, apply_radio_button_style, apply_segmented_style, apply_select_style,
    apply_slider_style, apply_switch_style, button_kind, text_input_size, text_input_variant,
    validate_segmented_style, validate_switch_style, validate_text_input_style,
};
pub(super) use layout_overlays::{
    apply_collapse_style, apply_context_menu_style, apply_dock_style, apply_drawer_style,
    apply_dropdown_menu_style, apply_dropdown_style, apply_menu_style, apply_message_style,
    apply_panel_style, apply_popconfirm_style, apply_popover_style, apply_splitter_style,
    apply_tab_view_style, validate_splitter_style,
};
#[cfg(feature = "color-picker")]
pub(super) use pickers::apply_color_picker_style;
#[cfg(feature = "date-picker")]
pub(super) use pickers::apply_date_picker_style;
#[cfg(feature = "time-picker")]
pub(super) use pickers::validate_time_picker_style;
pub(super) use supported_fields::supported_fields;

/// 接受当前支持的 regular／semibold 字重及数值别名，未知字重返回明确错误。
fn font_weight(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<Option<crate::FontWeight>, DeclarativeError> {
    property(element, style, "font-weight")
        .map(|value| match value {
            "regular" | "normal" | "400" => Ok(crate::FontWeight::REGULAR),
            "medium" | "500" | "semibold" | "600" | "bold" | "700" => {
                Ok(crate::FontWeight::SEMIBOLD)
            }
            _ => Err(build_error(
                element,
                "font-weight supports regular/400, medium/500, semibold/600, or bold/700",
            )),
        })
        .transpose()
}
