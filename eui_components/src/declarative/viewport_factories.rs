//! 视口、工具栏与检查器辅助复合组件的声明式工厂。

use eui::{
    DeclarativeError, IconRef, UiActionKind, Widget, WidgetChildPolicy, WidgetDescriptor,
    WidgetFactoryRegistry,
};

use super::helpers::{build_error, number, property};

pub(super) fn register(registry: &mut WidgetFactoryRegistry) -> Result<(), DeclarativeError> {
    let mut alignment_descriptor = WidgetDescriptor::custom("AlignmentStrip");
    alignment_descriptor.child_policy = WidgetChildPolicy::None;
    alignment_descriptor.properties = vec!["axis".into(), "selected".into(), "disabled".into()];
    alignment_descriptor.actions = vec![UiActionKind::SelectionChanged];
    registry.register_composite_descriptor(alignment_descriptor, |_, element, _| {
        let axis = match element.attribute("axis").unwrap_or("horizontal") {
            "horizontal" => crate::AlignmentAxis::Horizontal,
            "vertical" => crate::AlignmentAxis::Vertical,
            "cross" => crate::AlignmentAxis::Cross,
            _ => {
                return Err(build_error(
                    element,
                    "AlignmentStrip axis must be horizontal, vertical or cross",
                ));
            }
        };
        let mut widget = crate::AlignmentStripWidget::new(axis);
        if let Some(value) = element.attribute("selected") {
            widget
                .set_selected(Some(crate::AlignmentChoice::parse(value).ok_or_else(
                    || build_error(element, "invalid AlignmentStrip choice"),
                )?));
        }
        widget.set_enabled(match element.attribute("disabled") {
            None | Some("false") => true,
            Some("true") => false,
            _ => {
                return Err(build_error(
                    element,
                    "AlignmentStrip disabled must be true or false",
                ));
            }
        });
        Ok(Box::new(widget))
    })?;
    registry.register_layout_descriptor(
        "AlignmentStrip",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            ..Default::default()
        },
    )?;
    let mut anchor_descriptor = WidgetDescriptor::custom("AnchorPresetPicker");
    anchor_descriptor.child_policy = WidgetChildPolicy::None;
    anchor_descriptor.properties = vec!["disabled".into(), "value".into()];
    anchor_descriptor.actions = vec![UiActionKind::SelectionChanged];
    registry.register_composite_descriptor(anchor_descriptor, |_, element, _| {
        let mut widget = crate::AnchorPresetPickerWidget::new();
        widget.set_value(element.attribute("value").unwrap_or("自定义"));
        widget.set_enabled(match element.attribute("disabled") {
            None | Some("false") => true,
            Some("true") => false,
            _ => {
                return Err(build_error(
                    element,
                    "AnchorPresetPicker disabled must be true or false",
                ));
            }
        });
        Ok(Box::new(widget))
    })?;
    registry.register_layout_descriptor(
        "AnchorPresetPicker",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            ..Default::default()
        },
    )?;
    let mut viewport_descriptor = WidgetDescriptor::custom("ImageViewport");
    viewport_descriptor.properties = vec!["alt".into()];
    viewport_descriptor.actions = vec![
        UiActionKind::Moved,
        UiActionKind::Activated,
        UiActionKind::ValueChanged,
        UiActionKind::Cancelled,
    ];
    viewport_descriptor.child_policy = WidgetChildPolicy::None;
    registry.register_composite_descriptor(viewport_descriptor, |_context, element, _style| {
        // GPU image identity is created per UI instance and assigned by its host, never persisted.
        let mut viewport =
            crate::ImageViewport::new(cell_graphics::paint_image::ExternalImageId::new());
        viewport.set_alt(element.attribute("alt").unwrap_or("图像视口"));
        Ok(Box::new(viewport))
    })?;
    let mut tools_descriptor = WidgetDescriptor::custom("ViewportTools");
    tools_descriptor.child_policy = WidgetChildPolicy::Multiple;
    registry.register_composite_descriptor(tools_descriptor, |context, element, _style| {
        let mut content = None;
        let mut tools = None;
        let mut tool_layer = None;
        for region in &element.children {
            if region.children.len() != 1 {
                return Err(build_error(
                    region,
                    "viewport region requires exactly one child",
                ));
            }
            match region.tag.as_str() {
                "Content" if content.is_none() => {
                    content = Some(context.build_widget(&region.children[0])?)
                }
                "Tools" if tools.is_none() => {
                    tools = Some(context.build_widget(&region.children[0])?)
                }
                "ToolLayer" if tool_layer.is_none() => {
                    tool_layer = Some(context.build_widget(&region.children[0])?)
                }
                _ => {
                    return Err(build_error(
                        region,
                        "ViewportTools requires Content and either Tools or ToolLayer",
                    ));
                }
            }
        }
        let content = content.ok_or_else(|| build_error(element, "missing Content region"))?;
        let viewport = match (tools, tool_layer) {
            (Some(tools), None) => crate::ViewportTools::new(content, tools),
            (None, Some(layer)) => crate::ViewportTools::from_tool_layer(content, layer),
            _ => {
                return Err(build_error(
                    element,
                    "choose exactly one Tools or ToolLayer region",
                ));
            }
        };
        viewport
            .map(|widget| Box::new(widget) as Box<dyn Widget>)
            .map_err(|error| build_error(element, error.to_string()))
    })?;
    registry.register_layout_descriptor(
        "ImageViewport",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            participation: Some(eui::LayoutParticipation::Flow),
            ..Default::default()
        },
    )?;
    registry.register_layout_descriptor(
        "ViewportTools",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            child_topology: eui::LayoutChildTopology::SingleContentRegions(&[
                "Content",
                "Tools",
                "ToolLayer",
            ]),
            participation: Some(eui::LayoutParticipation::Flow),
            ..Default::default()
        },
    )?;
    let mut floating_descriptor = WidgetDescriptor::custom("FloatingToolPanel");
    floating_descriptor.child_policy = WidgetChildPolicy::Single;
    registry.register_composite_descriptor(floating_descriptor, |context, element, _style| {
        let body = element
            .children
            .first()
            .ok_or_else(|| build_error(element, "FloatingToolPanel requires one body"))?;
        Ok(Box::new(crate::FloatingToolPanel::new(
            context.build_widget(body)?,
        )))
    })?;
    registry.register_layout_descriptor(
        "FloatingToolPanel",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            participation: Some(eui::LayoutParticipation::Flow),
            ..Default::default()
        },
    )?;
    let mut toolbar_descriptor = WidgetDescriptor::custom("EditToolbar");
    toolbar_descriptor.child_policy = WidgetChildPolicy::Single;
    toolbar_descriptor.properties = vec!["width".into()];
    registry.register_composite_descriptor(toolbar_descriptor, |context, element, _style| {
        let body = element
            .children
            .first()
            .ok_or_else(|| build_error(element, "EditToolbar requires one body"))?;
        let mut toolbar = crate::EditToolbar::new(context.build_widget(body)?);
        if let Some(width) = element.attribute("width") {
            let width = width
                .parse::<f32>()
                .map_err(|_| build_error(element, "invalid EditToolbar width"))?;
            toolbar.set_width(width);
        }
        Ok(Box::new(toolbar))
    })?;
    registry.register_layout_descriptor(
        "EditToolbar",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            child_topology: eui::LayoutChildTopology::Widgets,
            participation: Some(eui::LayoutParticipation::Flow),
            ..Default::default()
        },
    )?;
    let mut button_descriptor = WidgetDescriptor::custom("EditToolbarButton");
    button_descriptor.child_policy = WidgetChildPolicy::None;
    button_descriptor.properties = vec!["text".into(), "icon-ref".into(), "on-click".into()];
    button_descriptor.actions = vec![UiActionKind::Activated];
    registry.register_composite_descriptor(button_descriptor, |_, element, _| {
        let icon = element
            .attribute("icon-ref")
            .ok_or_else(|| build_error(element, "EditToolbarButton requires icon-ref"))?;
        let icon = IconRef::parse(icon)
            .map_err(|error| build_error(element, format!("invalid icon-ref: {error}")))?;
        Ok(Box::new(
            crate::navigation::edit_toolbar::edit_toolbar_button_with_icon_ref(
                element.attribute("text").unwrap_or_default(),
                icon,
            ),
        ))
    })?;
    registry.register_layout_descriptor(
        "EditToolbarButton",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            participation: Some(eui::LayoutParticipation::Flow),
            ..Default::default()
        },
    )?;
    let mut axes_descriptor = WidgetDescriptor::custom("AxisTripleField");
    axes_descriptor.child_policy = WidgetChildPolicy::Multiple;
    axes_descriptor.properties = vec!["labels".into()];
    registry.register_composite_descriptor(axes_descriptor, |context, element, style| {
        let inside = match element.attribute("labels").unwrap_or("outside") {
            "inside" => true,
            "outside" => false,
            _ => {
                return Err(build_error(
                    element,
                    "AxisTripleField labels must be inside or outside",
                ));
            }
        };
        let mut fields = [None, None, None];
        for region in &element.children {
            let index = match region.tag.as_str() {
                "X" => 0,
                "Y" => 1,
                "Z" => 2,
                _ => return Err(build_error(region, "AxisTripleField accepts X, Y and Z")),
            };
            if fields[index].replace(region).is_some() || region.children.len() != 1 {
                return Err(build_error(region, "each axis requires exactly one field"));
            }
        }
        let mut row = eui::HBox::new();
        row.set_padding(math::Vec2::ZERO);
        row.set_spacing(
            property(element, style, "spacing")
                .map(|value| number(value, element, "spacing"))
                .transpose()?
                .unwrap_or(4.)
                .max(0.),
        );
        for (index, axis) in ["X", "Y", "Z"].into_iter().enumerate() {
            let region = fields[index]
                .ok_or_else(|| build_error(element, "AxisTripleField needs X, Y and Z"))?;
            let color = match index {
                0 => math::Color32::from_rgb(233, 117, 128),
                1 => math::Color32::from_rgb(119, 194, 139),
                _ => math::Color32::from_rgb(118, 171, 233),
            };
            if inside {
                let mut field = context.build_widget(&region.children[0])?;
                let input = field
                    .as_any_mut()
                    .downcast_mut::<eui::InputNumber>()
                    .ok_or_else(|| build_error(region, "inside axis labels require InputNumber"))?;
                input.set_prefix(axis);
                input.set_prefix_color(color);
                row.add_child_with_slot(
                    field,
                    eui::layout::LinearSlot {
                        grow: 1.,
                        cross_align: eui::layout::Align::Stretch,
                        ..Default::default()
                    },
                )
                .map_err(|error| build_error(region, error.to_string()))?;
                continue;
            }
            let mut axis_row = eui::HBox::new();
            axis_row.set_padding(math::Vec2::ZERO);
            axis_row.set_spacing(2.);
            let mut label = eui::Label::new(axis);
            let style = label.style_mut();
            style.font_size = 11.;
            style.padding = math::Vec2::new(1., 4.);
            style.min_size = Some(math::Vec2::new(14., 26.));
            style.text_color = color;
            axis_row.push(label);
            axis_row.add_child(context.build_widget(&region.children[0])?);
            row.push(axis_row);
        }
        Ok(Box::new(row))
    })?;
    registry.register_layout_descriptor(
        "AxisTripleField",
        eui::WidgetLayoutDescriptor {
            capability: eui::WidgetLayoutCapability::Slot,
            child_topology: eui::LayoutChildTopology::SingleContentRegions(&["X", "Y", "Z"]),
            participation: Some(eui::LayoutParticipation::Flow),
            ..Default::default()
        },
    )?;
    Ok(())
}
