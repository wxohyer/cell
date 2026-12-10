//! 从 XML 元素纯解析父容器拥有的 Slot 属性。
//! 这里只读取 `UiElement::attributes`；CSS 级联与动态绑定必须先解析来源，
//! 本模块不负责这两条路径。

use crate::layout::{
    Align, AnchorAxis, AnchorSlot, CanvasSlot, Insets, ItemLayout, LayoutLength, LayoutSize,
    LinearSlot, OverlaySlot, SizeLimits,
};
use math::Vec2;

use super::{DeclarativeError, UiElement, build_error};

const COMMON: &[&str] = &[
    "slot-width",
    "slot-height",
    "slot-min-width",
    "slot-min-height",
    "slot-max-width",
    "slot-max-height",
    "slot-margin",
];

/// 纯解析锚点、枢轴和公共尺寸字段，拒绝拉伸锚与旧固定尺寸冲突后返回候选 Slot。
pub(super) fn parse_anchor_slot(element: &UiElement) -> Result<AnchorSlot, DeclarativeError> {
    validate_attributes(
        element,
        &["slot-x", "slot-y", "slot-pivot-x", "slot-pivot-y"],
    )?;
    let slot = AnchorSlot {
        item: parse_item(element)?,
        x: optional(element, "slot-x", parse_anchor_axis)?.unwrap_or_default(),
        y: optional(element, "slot-y", parse_anchor_axis)?.unwrap_or_default(),
        pivot: Vec2::new(
            optional(element, "slot-pivot-x", parse_scalar)?.unwrap_or(0.0),
            optional(element, "slot-pivot-y", parse_scalar)?.unwrap_or(0.0),
        ),
    };
    for (axis, legacy, field) in [(slot.x, "width", "slot-x"), (slot.y, "height", "slot-y")] {
        if matches!(axis, AnchorAxis::Stretch { .. }) {
            reject_legacy_size(element, legacy, field)?;
        }
    }
    slot.validate()
        .map_err(|error| build_error(element, error.to_string()))?;
    Ok(slot)
}

/// 纯解析局部叠放的对齐和尺寸；拉伸对齐与旧尺寸冲突时拒绝。
pub(super) fn parse_overlay_slot(element: &UiElement) -> Result<OverlaySlot, DeclarativeError> {
    validate_attributes(element, &["slot-align-x", "slot-align-y"])?;
    let slot = OverlaySlot {
        item: parse_item(element)?,
        horizontal: optional(element, "slot-align-x", parse_align)?.unwrap_or_default(),
        vertical: optional(element, "slot-align-y", parse_align)?.unwrap_or_default(),
    };
    for (align, legacy, field) in [
        (slot.horizontal, "width", "slot-align-x"),
        (slot.vertical, "height", "slot-align-y"),
    ] {
        if align == Align::Stretch {
            reject_legacy_size(element, legacy, field)?;
        }
    }
    slot.validate()
        .map_err(|error| build_error(element, error.to_string()))?;
    Ok(slot)
}

/// 此处不解释父容器方向；grow 与显式主轴长度的冲突由 HBox/VBox 挂载或更新 Slot 时校验。
pub(super) fn parse_linear_slot(element: &UiElement) -> Result<LinearSlot, DeclarativeError> {
    validate_attributes(element, &["slot-grow", "slot-cross-align"])?;
    let slot = LinearSlot {
        item: parse_item(element)?,
        grow: optional(element, "slot-grow", parse_scalar)?.unwrap_or(0.0),
        cross_align: optional(element, "slot-cross-align", parse_align)?.unwrap_or_default(),
    };
    slot.validate()
        .map_err(|error| build_error(element, error.to_string()))?;
    Ok(slot)
}

/// Wrap 只拥有公共尺寸、范围与外边距字段。
pub(super) fn parse_item_slot(element: &UiElement) -> Result<ItemLayout, DeclarativeError> {
    validate_attributes(element, &[])?;
    parse_item(element)
}

/// Canvas 仅拥有画布坐标 (x, y)、尺寸 (width, height) 与前后层级 z-index。
pub(super) fn parse_canvas_slot(element: &UiElement) -> Result<CanvasSlot, DeclarativeError> {
    const CANVAS_ALLOWED: &[&str] = &[
        "slot-x",
        "slot-y",
        "slot-width",
        "slot-height",
        "slot-z-index",
    ];
    for key in element.attributes.keys() {
        if key.starts_with("slot-") && !CANVAS_ALLOWED.contains(&key.as_str()) {
            return Err(build_error(
                element,
                format!("'{key}' is not supported by this parent slot"),
            ));
        }
    }
    for (field, legacy) in [("slot-width", "width"), ("slot-height", "height")] {
        if element.attribute(field).is_some() {
            reject_legacy_size(element, legacy, field)?;
        }
    }
    let slot = CanvasSlot {
        x: optional(element, "slot-x", parse_pixels)?.unwrap_or(0.0),
        y: optional(element, "slot-y", parse_pixels)?.unwrap_or(0.0),
        width: optional(element, "slot-width", parse_length)?.unwrap_or_default(),
        height: optional(element, "slot-height", parse_length)?.unwrap_or_default(),
        z_index: optional(element, "slot-z-index", parse_i32)?.unwrap_or(0),
    };
    slot.validate()
        .map_err(|error| build_error(element, error.to_string()))?;
    Ok(slot)
}

/// 单值或双值保持原纵向/横向约定，四值按 CSS 四边顺序解析。
pub(super) fn container_padding(
    element: &UiElement,
    style: &super::ResolvedStyle,
) -> Result<Option<Insets>, DeclarativeError> {
    let Some(raw) = super::property(element, style, "padding") else {
        return Ok(None);
    };
    let insets = if raw.split_whitespace().count() == 4 {
        parse_insets(element, "padding", raw)?
    } else {
        let value = super::parse_vector(raw, element, "padding")?;
        Insets {
            left: value.x,
            right: value.x,
            top: value.y,
            bottom: value.y,
        }
    };
    insets
        .validate()
        .map_err(|error| build_error(element, error.to_string()))?;
    Ok(Some(insets))
}

/// 读取可选二维像素值并要求有限非负；缺失不写默认几何。
pub(super) fn nonnegative_vector(
    element: &UiElement,
    style: &super::ResolvedStyle,
    field: &str,
) -> Result<Option<Vec2>, DeclarativeError> {
    let value = if field == "cell-size" {
        super::optional_vector(element, style, field)?
    } else {
        super::vector(element, style, field)?
    };
    if value.is_some_and(|value| {
        !value.x.is_finite() || !value.y.is_finite() || value.x < 0.0 || value.y < 0.0
    }) {
        return Err(build_error(
            element,
            format!("'{field}' requires finite nonnegative pixels"),
        ));
    }
    Ok(value)
}

/// 拒绝同时声明 gap 与 spacing，再解析可选二维 gap；旧 spacing 由容器路径单独处理。
pub(super) fn container_gap(
    element: &UiElement,
    style: &super::ResolvedStyle,
) -> Result<Option<Vec2>, DeclarativeError> {
    if super::property(element, style, "gap").is_some()
        && super::property(element, style, "spacing").is_some()
    {
        return Err(build_error(
            element,
            "'gap' and 'spacing' cannot both be specified",
        ));
    }
    nonnegative_vector(element, style, "gap")
}

/// 在旧布局或 Slot 分配前约束外部作者提供的轨道索引。
pub(super) fn validate_grid_indices(element: &UiElement) -> Result<(), DeclarativeError> {
    for field in ["row", "column"] {
        if super::usize_attribute(element, field)?.is_some_and(|value| value > 65535) {
            return Err(build_error(
                element,
                format!("'{field}' must be at most 65535"),
            ));
        }
    }
    Ok(())
}

/// 读取等分网格列数并检查上限；缺省或零值统一为一列。
pub(super) fn uniform_columns(element: &UiElement) -> Result<usize, DeclarativeError> {
    let columns = super::usize_attribute(element, "columns")?.unwrap_or(1);
    if columns > 65536 {
        return Err(build_error(element, "'columns' must be at most 65536"));
    }
    Ok(columns.max(1))
}

/// 固有尺寸轨道不能提供确定的百分比计算基准。
pub(super) fn validate_grid_slot_basis(
    element: &UiElement,
    slot: &OverlaySlot,
    cell_size: Option<Vec2>,
) -> Result<(), DeclarativeError> {
    if cell_size.is_none() {
        for (field, length) in [
            ("slot-width", slot.item.size.width),
            ("slot-height", slot.item.size.height),
        ] {
            if matches!(length, LayoutLength::Percent(_)) {
                return Err(build_error(
                    element,
                    format!(
                        "'{field}' requires an explicit parent 'cell-size'; Auto grid cells have no percentage basis"
                    ),
                ));
            }
        }
    }
    Ok(())
}

fn validate_attributes(element: &UiElement, extra: &[&str]) -> Result<(), DeclarativeError> {
    for key in element.attributes.keys() {
        if key.starts_with("slot-")
            && !COMMON.contains(&key.as_str())
            && !extra.contains(&key.as_str())
        {
            return Err(build_error(
                element,
                format!("'{key}' is not supported by this parent slot"),
            ));
        }
    }
    for (field, legacy) in [("slot-width", "width"), ("slot-height", "height")] {
        if element.attribute(field).is_some() {
            reject_legacy_size(element, legacy, field)?;
        }
    }
    Ok(())
}

fn reject_legacy_size(
    element: &UiElement,
    legacy: &str,
    field: &str,
) -> Result<(), DeclarativeError> {
    // `<SizeBox>` owns `width`/`height` as intrinsic box-constraint attributes rather than legacy parent-slot fields.
    if element.tag == "SizeBox" {
        return Ok(());
    }
    if element.attribute(legacy).is_some() {
        return Err(build_error(
            element,
            format!("'{field}' and legacy '{legacy}' declare conflicting sizes on the same axis"),
        ));
    }
    Ok(())
}

fn parse_item(element: &UiElement) -> Result<ItemLayout, DeclarativeError> {
    let item = ItemLayout {
        size: LayoutSize {
            width: optional(element, "slot-width", parse_length)?.unwrap_or_default(),
            height: optional(element, "slot-height", parse_length)?.unwrap_or_default(),
        },
        limits: SizeLimits {
            min: Vec2::new(
                optional(element, "slot-min-width", parse_pixels)?.unwrap_or(0.0),
                optional(element, "slot-min-height", parse_pixels)?.unwrap_or(0.0),
            ),
            max: [
                optional(element, "slot-max-width", parse_pixels)?,
                optional(element, "slot-max-height", parse_pixels)?,
            ],
        },
        margin: optional(element, "slot-margin", parse_insets)?.unwrap_or_default(),
    };
    item.validate()
        .map_err(|error| build_error(element, error.to_string()))?;
    Ok(item)
}

fn optional<T>(
    element: &UiElement,
    field: &str,
    parse: impl FnOnce(&UiElement, &str, &str) -> Result<T, DeclarativeError>,
) -> Result<Option<T>, DeclarativeError> {
    element
        .attribute(field)
        .map(|raw| parse(element, field, raw.trim()))
        .transpose()
}

fn parse_scalar(element: &UiElement, field: &str, raw: &str) -> Result<f32, DeclarativeError> {
    raw.trim()
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| build_error(element, format!("'{field}' requires a finite number")))
}

fn parse_pixels(element: &UiElement, field: &str, raw: &str) -> Result<f32, DeclarativeError> {
    parse_scalar(element, field, raw.trim().strip_suffix("px").unwrap_or(raw))
}

fn parse_i32(element: &UiElement, field: &str, raw: &str) -> Result<i32, DeclarativeError> {
    raw.trim()
        .parse::<i32>()
        .map_err(|_| build_error(element, format!("'{field}' requires a 32-bit integer")))
}

fn parse_length(
    element: &UiElement,
    field: &str,
    raw: &str,
) -> Result<LayoutLength, DeclarativeError> {
    let length = if raw == "auto" {
        LayoutLength::Auto
    } else if let Some(percent) = raw.strip_suffix('%') {
        LayoutLength::Percent(parse_scalar(element, field, percent)? / 100.0)
    } else {
        LayoutLength::Pixels(parse_pixels(element, field, raw)?)
    };
    length
        .validate()
        .map_err(|error| build_error(element, format!("'{field}': {error}")))?;
    Ok(length)
}

fn parse_align(element: &UiElement, field: &str, raw: &str) -> Result<Align, DeclarativeError> {
    match raw {
        "start" => Ok(Align::Start),
        "center" => Ok(Align::Center),
        "end" => Ok(Align::End),
        "stretch" => Ok(Align::Stretch),
        _ => Err(build_error(
            element,
            format!("'{field}' must be start, center, end or stretch"),
        )),
    }
}

/// 按一、二或四值语法解析边距并校验各分量，保留字段名用于错误定位。
pub(super) fn parse_insets(
    element: &UiElement,
    field: &str,
    raw: &str,
) -> Result<Insets, DeclarativeError> {
    let values = raw
        .split_ascii_whitespace()
        .take(5)
        .map(|value| parse_pixels(element, field, value))
        .collect::<Result<Vec<_>, _>>()?;
    let insets = match values.as_slice() {
        [all] => Insets {
            left: *all,
            top: *all,
            right: *all,
            bottom: *all,
        },
        [vertical, horizontal] => Insets {
            left: *horizontal,
            top: *vertical,
            right: *horizontal,
            bottom: *vertical,
        },
        [top, right, bottom, left] => Insets {
            left: *left,
            top: *top,
            right: *right,
            bottom: *bottom,
        },
        _ => {
            return Err(build_error(
                element,
                format!("'{field}' requires 1, 2 or 4 pixel values"),
            ));
        }
    };
    insets
        .validate()
        .map_err(|error| build_error(element, format!("'{field}': {error}")))?;
    Ok(insets)
}

fn parse_anchor_axis(
    element: &UiElement,
    field: &str,
    raw: &str,
) -> Result<AnchorAxis, DeclarativeError> {
    let (function, args) = raw.split_once('(').ok_or_else(|| {
        build_error(
            element,
            format!("'{field}' requires point(...) or stretch(...)"),
        )
    })?;
    let args = args.strip_suffix(')').ok_or_else(|| {
        build_error(
            element,
            format!("'{field}' has an unclosed anchor expression"),
        )
    })?;
    let values = args.split(',').take(5).map(str::trim).collect::<Vec<_>>();
    let axis = match (function.trim(), values.as_slice()) {
        ("point", [at, offset]) => AnchorAxis::Point {
            at: parse_scalar(element, field, at)?,
            offset: parse_pixels(element, field, offset)?,
        },
        ("stretch", [min, max, start, end]) => AnchorAxis::Stretch {
            min: parse_scalar(element, field, min)?,
            max: parse_scalar(element, field, max)?,
            start_inset: parse_pixels(element, field, start)?,
            end_inset: parse_pixels(element, field, end)?,
        },
        _ => {
            return Err(build_error(
                element,
                format!(
                    "'{field}' requires point(at, offset) or stretch(min, max, startInset, endInset)"
                ),
            ));
        }
    };
    axis.validate()
        .map_err(|error| build_error(element, format!("'{field}': {error}")))?;
    Ok(axis)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UiDocument;

    fn element(attributes: &str) -> UiElement {
        UiDocument::parse(&format!("<Button {attributes}/>"))
            .unwrap()
            .root
    }

    #[test]
    fn missing_slot_attributes_use_public_defaults() {
        let element = element("text=\"Content\" width=\"80\"");
        assert_eq!(parse_anchor_slot(&element).unwrap(), AnchorSlot::default());
        assert_eq!(
            parse_overlay_slot(&element).unwrap(),
            OverlaySlot::default()
        );
        assert_eq!(parse_linear_slot(&element).unwrap(), LinearSlot::default());
    }

    #[test]
    fn anchor_percent_and_signed_offset_have_the_documented_geometry() {
        let slot = parse_anchor_slot(&element(
            r#"slot-width="50%" slot-height="28px"
            slot-x="point(0.5, 0px)" slot-y="point(1, -16px)"
            slot-pivot-x="0.5" slot-pivot-y="1""#,
        ))
        .unwrap();
        let parent = math::Rect::from_min_max(Vec2::ZERO, Vec2::new(200.0, 100.0));
        let actual = slot.resolve(parent, Vec2::ZERO).unwrap();
        assert_eq!(
            actual,
            math::Rect::from_min_max(Vec2::new(50.0, 56.0), Vec2::new(150.0, 84.0))
        );
    }

    #[test]
    fn overlay_align_and_css_order_margins_are_parsed() {
        let slot = parse_overlay_slot(&element(
            r#"slot-width="80.5px" slot-height="auto"
            slot-margin="1px 2px 3px 4px" slot-align-x="center" slot-align-y="stretch""#,
        ))
        .unwrap();
        assert_eq!(slot.item.size.width, LayoutLength::Pixels(80.5));
        assert_eq!(slot.horizontal, Align::Center);
        assert_eq!(slot.vertical, Align::Stretch);
        assert_eq!(
            slot.item.margin,
            Insets {
                top: 1.0,
                right: 2.0,
                bottom: 3.0,
                left: 4.0
            }
        );
        assert_eq!(
            parse_overlay_slot(&element(r#"slot-margin="3 5""#))
                .unwrap()
                .item
                .margin,
            Insets {
                top: 3.0,
                right: 5.0,
                bottom: 3.0,
                left: 5.0
            }
        );
    }

    #[test]
    fn linear_grow_and_cross_alignment_use_common_validation() {
        let slot = parse_linear_slot(&element(
            r#"slot-grow="2.5" slot-cross-align="end" slot-min-width="40px""#,
        ))
        .unwrap();
        assert_eq!(slot.grow, 2.5);
        assert_eq!(slot.cross_align, Align::End);
        assert_eq!(slot.item.limits.min.x, 40.0);
        assert!(parse_linear_slot(&element(r#"slot-grow="-1""#)).is_err());
    }

    #[test]
    fn wrong_parent_and_unknown_slot_attributes_are_rejected() {
        assert!(parse_anchor_slot(&element(r#"slot-align-x="center""#)).is_err());
        assert!(parse_overlay_slot(&element(r#"slot-x="point(0, 0)""#)).is_err());
        assert!(parse_linear_slot(&element(r#"slot-pivot-y="1""#)).is_err());
        assert!(parse_overlay_slot(&element(r#"slot-wdith="50%""#)).is_err());
        assert!(parse_canvas_slot(&element(r#"slot-margin="8px""#)).is_err());
        assert!(parse_canvas_slot(&element(r#"slot-min-width="40px""#)).is_err());
        assert!(parse_canvas_slot(&element(r#"slot-max-width="200px""#)).is_err());
        let canvas = parse_canvas_slot(&element(
            r#"slot-x="12px" slot-y="24px" slot-width="100px" slot-height="auto" slot-z-index="3""#,
        ))
        .unwrap();
        assert_eq!(canvas.x, 12.0);
        assert_eq!(canvas.y, 24.0);
        assert_eq!(canvas.width, LayoutLength::Pixels(100.0));
        assert_eq!(canvas.height, LayoutLength::Auto);
        assert_eq!(canvas.z_index, 3);
    }

    #[test]
    fn explicit_and_implicit_slot_sizes_reject_same_axis_legacy_dimensions() {
        assert!(parse_overlay_slot(&element(r#"width="80" slot-width="50%""#)).is_err());
        assert!(parse_anchor_slot(&element(r#"height="80" slot-height="auto""#)).is_err());
        assert!(parse_anchor_slot(&element(r#"width="80" slot-x="stretch(0, 1, 0, 0)""#)).is_err());
        assert!(parse_overlay_slot(&element(r#"width="80" slot-align-x="stretch""#)).is_err());
        assert!(parse_overlay_slot(&element(r#"width="80" slot-height="20px""#)).is_ok());

        let size_box = UiDocument::parse(
            r#"<SizeBox width="132" height="36" slot-width="auto" slot-height="auto"/>"#,
        )
        .unwrap()
        .root;
        assert!(parse_linear_slot(&size_box).is_ok());
        assert!(parse_overlay_slot(&size_box).is_ok());
        assert!(parse_anchor_slot(&size_box).is_ok());
        assert!(parse_canvas_slot(&size_box).is_ok());
    }

    #[test]
    fn malformed_numbers_units_and_limits_are_rejected() {
        for attributes in [
            r#"slot-width="NaN""#,
            r#"slot-height="inf""#,
            r#"slot-width="1e40px""#,
            r#"slot-width="-1px""#,
            r#"slot-width="101%""#,
            r#"slot-width="2fr""#,
            r#"slot-width="calc(50%)""#,
            r#"slot-min-width="20%""#,
            r#"slot-min-width="30" slot-max-width="20""#,
            r#"slot-margin="-1px""#,
            r#"slot-margin="1 2 3""#,
            r#"slot-align-x="middle""#,
        ] {
            assert!(
                parse_overlay_slot(&element(attributes)).is_err(),
                "accepted {attributes}"
            );
        }
    }

    #[test]
    fn anchor_expression_and_combination_errors_are_rejected() {
        for attributes in [
            r#"slot-x="point(0)""#,
            r#"slot-x="point(0, 2px""#,
            r#"slot-x="point(0, 2px, 3px)""#,
            r#"slot-x="point(2, 0)""#,
            r#"slot-x="stretch(1, 0, 0, 0)""#,
            r#"slot-x="stretch(0, 1, -1, 0)""#,
            r#"slot-pivot-y="1.1""#,
            r#"slot-x="stretch(0, 1, 0, 0)" slot-width="50%""#,
        ] {
            assert!(
                parse_anchor_slot(&element(attributes)).is_err(),
                "accepted {attributes}"
            );
        }
        assert!(parse_anchor_slot(&element(r#"slot-x="stretch(0, 1, 8px, 8px)""#)).is_ok());
    }
}
