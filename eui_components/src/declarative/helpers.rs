//! 声明式复合组件属性、图标、命令绑定与错误构造辅助函数。

use std::sync::Arc;

use cell_graphics::SvgIcon;
use eui::{
    BindingProperty, DeclarativeError, IconRef, UiAction, UiActionKind, UiActionValue, UiElement,
    UiValue, Widget,
};
use math::Color32;

use crate::{ActivityIcon, CommandInput, ProjectExplorerState};

pub(super) fn reject_item_binding(element: &UiElement) -> Result<(), DeclarativeError> {
    if element.attribute("bind").is_some() || element.attribute("bind-property").is_some() {
        return Err(build_error(
            element,
            format!(
                "{} is a keyed item, not a bindable Widget; update it through its host",
                element.tag
            ),
        ));
    }
    Ok(())
}

pub(super) fn optional_icon_ref(element: &UiElement) -> Result<Option<IconRef>, DeclarativeError> {
    let Some(value) = element.attribute("icon-ref") else {
        return Ok(None);
    };
    if [
        "icon",
        "icon-path",
        "icon-view-box",
        "icon-mode",
        "icon-stroke-width",
    ]
    .iter()
    .any(|name| element.attribute(name).is_some())
    {
        return Err(build_error(
            element,
            "icon-ref cannot be combined with legacy icon or icon-path attributes",
        ));
    }
    if value.is_empty() {
        return Ok(None);
    }
    IconRef::parse(value)
        .map(Some)
        .map_err(|error| build_error(element, format!("invalid icon-ref: {error}")))
}

pub(super) fn optional_activity_icon(element: &UiElement) -> Result<Option<ActivityIcon>, DeclarativeError> {
    reject_item_binding(element)?;
    if element.attribute("icon-ref").is_some() {
        return optional_icon_ref(element).map(|reference| reference.map(ActivityIcon::Ref));
    }
    if element.attribute("icon").is_some() && element.attribute("icon-path").is_some() {
        return Err(build_error(element, "use only one of icon and icon-path"));
    }
    if let Some(glyph) = element.attribute("icon") {
        return Ok(Some(ActivityIcon::glyph(glyph)));
    }
    let Some(path) = element.attribute("icon-path") else {
        return Ok(None);
    };
    let view_box = element.attribute("icon-view-box").unwrap_or("0 0 24 24");
    let mode = element.attribute("icon-mode").unwrap_or("stroke");
    let stroke_width = element
        .attribute("icon-stroke-width")
        .map(|value| number(value, element, "icon-stroke-width"))
        .transpose()?
        .unwrap_or(1.5)
        .max(0.1);
    let path = escape_xml_attribute(path);
    let view_box = escape_xml_attribute(view_box);
    let paint = match mode {
        "fill" => "fill=\"#000000\"".to_owned(),
        "stroke" => format!(
            "fill=\"none\" stroke=\"#000000\" stroke-width=\"{stroke_width}\" stroke-linecap=\"round\" stroke-linejoin=\"round\""
        ),
        value => {
            return Err(build_error(
                element,
                format!("icon-mode must be fill or stroke, got '{value}'"),
            ));
        }
    };
    let source = format!("<svg viewBox=\"{view_box}\"><path d=\"{path}\" {paint}/></svg>");
    let icon = SvgIcon::parse(&source)
        .map(Arc::new)
        .map_err(|error| build_error(element, format!("invalid Activity SVG icon: {error}")))?;
    Ok(Some(match mode {
        "fill" => ActivityIcon::svg(icon),
        "stroke" => ActivityIcon::svg_stroke(icon, stroke_width),
        _ => unreachable!("icon mode was validated"),
    }))
}

pub(super) fn escape_xml_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub(super) fn apply_command_binding(
    widget: &mut dyn Widget,
    property: BindingProperty,
    value: &UiValue,
) -> bool {
    if property != BindingProperty::Text {
        return false;
    }
    let Some(widget) = widget.as_any_mut().downcast_mut::<CommandInput>() else {
        return false;
    };
    let value = value.display_text();
    if widget.text() == value {
        return false;
    }
    widget.set_text(value);
    true
}

pub(super) fn capture_command_binding(
    _widget: &dyn Widget,
    property: BindingProperty,
    action: &UiAction,
) -> Option<UiValue> {
    match (property, action.kind, &action.value) {
        (
            BindingProperty::Text,
            UiActionKind::ValueChanged | UiActionKind::Submitted,
            UiActionValue::Text(value),
        ) => Some(UiValue::Text(value.clone())),
        _ => None,
    }
}

pub(super) fn property<'a>(
    element: &'a UiElement,
    style: &'a eui::ResolvedStyle,
    name: &str,
) -> Option<&'a str> {
    element.attribute(name).or_else(|| style.get(name))
}

pub(super) fn required<'a>(element: &'a UiElement, name: &str) -> Result<&'a str, DeclarativeError> {
    element
        .attribute(name)
        .ok_or_else(|| build_error(element, format!("missing required '{name}'")))
}

pub(super) fn explorer_state(element: &UiElement) -> Result<ProjectExplorerState, DeclarativeError> {
    match element.attribute("state").unwrap_or("no-project") {
        "no-project" => Ok(ProjectExplorerState::NoProject),
        "loading" => Ok(ProjectExplorerState::Loading),
        "ready" => Ok(ProjectExplorerState::Ready),
        "read-only" => Ok(ProjectExplorerState::ReadOnly),
        "error" => Ok(ProjectExplorerState::Error),
        "conflict" => Ok(ProjectExplorerState::Conflict),
        value => Err(build_error(
            element,
            format!("project browser state is invalid: '{value}'"),
        )),
    }
}

pub(super) fn number(value: &str, element: &UiElement, name: &str) -> Result<f32, DeclarativeError> {
    value
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| build_error(element, format!("'{name}' must be a finite number")))
}

pub(super) fn integer(value: &str, element: &UiElement, name: &str) -> Result<i32, DeclarativeError> {
    value
        .parse::<i32>()
        .map_err(|_| build_error(element, format!("'{name}' must be an integer")))
}

pub(super) fn parse_color(value: &str, element: &UiElement, name: &str) -> Result<Color32, DeclarativeError> {
    Color32::from_hex_str(value).map_err(|_| {
        build_error(
            element,
            format!("'{name}' expects #RGB, #RGBA, #RRGGBB, or #RRGGBBAA"),
        )
    })
}

pub(super) fn boolean(
    value: Option<&str>,
    default: bool,
    element: &UiElement,
    name: &str,
) -> Result<bool, DeclarativeError> {
    match value {
        None => Ok(default),
        Some("true") => Ok(true),
        Some("false") => Ok(false),
        Some(value) => Err(build_error(
            element,
            format!("'{name}' must be true or false, got '{value}'"),
        )),
    }
}

pub(super) fn build_error(element: &UiElement, message: impl Into<String>) -> DeclarativeError {
    DeclarativeError::Build {
        tag: element.tag.clone(),
        message: message.into(),
    }
}

