use super::super::*;
use super::bounded_segmented_text;

/// 分隔容器的根配置；与各面板尺寸和保留内容独立。
pub(in crate::declarative::builder) struct SplitterParameters {
    orientation: SplitterOrientation,
    lazy: bool,
    disabled: bool,
    collapse_icons: SplitterCollapseIconMode,
    semantics_label: Option<String>,
}

impl SplitterParameters {
    /// 对未声明且此前也未被声明式接管的配置，沿用控件当前值并返回本轮声明位图。
    /// 只处理配置所有权，不重放选择、数值或内容身份。
    pub(in crate::declarative::builder) fn inherit_undeclared(
        &mut self,
        splitter: &Splitter,
        style: &ResolvedStyle,
        previous_declared: u8,
    ) -> u8 {
        let mut declared = 0;
        for (index, name) in [
            "orientation",
            "lazy",
            "disabled",
            "collapse-icons",
            "semantics-label",
        ]
        .into_iter()
        .enumerate()
        {
            let bit = 1 << index;
            if style.get(name).is_some() {
                declared |= bit;
            } else if previous_declared & bit == 0 {
                match name {
                    "orientation" => self.orientation = splitter.orientation(),
                    "lazy" => self.lazy = splitter.is_lazy(),
                    "disabled" => self.disabled = !splitter.is_enabled(),
                    "collapse-icons" => self.collapse_icons = splitter.collapse_icon_mode(),
                    "semantics-label" => {
                        self.semantics_label = splitter.semantics_label().map(str::to_owned)
                    }
                    _ => unreachable!(),
                }
            }
        }
        declared
    }

    /// 把已解析的非值配置投影到已有控件；不重建内容，不执行作品命令。
    pub(in crate::declarative::builder) fn apply(self, splitter: &mut Splitter) {
        splitter.set_orientation(self.orientation);
        splitter.set_lazy(self.lazy);
        splitter.set_enabled(!self.disabled);
        splitter.set_collapse_icon_mode(self.collapse_icons);
        splitter.set_semantics_label(self.semantics_label);
    }
}

/// 解析分隔方向、lazy、禁用与折叠图标配置；只生成参数，不构建内容面板。
pub(in crate::declarative::builder) fn splitter_parameters(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<SplitterParameters, DeclarativeError> {
    let orientation = match property(element, style, "orientation")
        .unwrap_or("horizontal")
        .trim()
    {
        "horizontal" => SplitterOrientation::Horizontal,
        "vertical" => SplitterOrientation::Vertical,
        _ => {
            return Err(build_error(
                element,
                "Splitter orientation must be horizontal or vertical",
            ));
        }
    };
    let collapse_icons = match property(element, style, "collapse-icons")
        .unwrap_or("auto")
        .trim()
    {
        "auto" => SplitterCollapseIconMode::Auto,
        "always" => SplitterCollapseIconMode::Always,
        "hidden" => SplitterCollapseIconMode::Hidden,
        _ => {
            return Err(build_error(
                element,
                "Splitter collapse-icons must be auto, always, or hidden",
            ));
        }
    };
    Ok(SplitterParameters {
        orientation,
        lazy: splitter_bool(property(element, style, "lazy"), element, "lazy", false)?,
        disabled: splitter_bool(
            property(element, style, "disabled"),
            element,
            "disabled",
            false,
        )?,
        collapse_icons,
        semantics_label: property(element, style, "semantics-label")
            .map(|text| {
                bounded_segmented_text(text, element, "Splitter semantics-label").map(str::to_owned)
            })
            .transpose()?,
    })
}

fn splitter_bool(
    value: Option<&str>,
    element: &UiElement,
    name: &str,
    default: bool,
) -> Result<bool, DeclarativeError> {
    match value.map(str::trim) {
        None => Ok(default),
        Some("false") => Ok(false),
        Some("true") => Ok(true),
        _ => Err(build_error(
            element,
            format!("{name} must be true or false"),
        )),
    }
}

/// 在面板数量预算内校验专用包装语法、尺寸和属性，完整成功后返回配置集合。
fn splitter_panel_configs(
    element: &UiElement,
) -> Result<Vec<SplitterPanelConfig>, DeclarativeError> {
    if element.children.len() > 64 {
        return Err(build_error(
            element,
            "Splitter accepts at most 64 SplitterPanel children",
        ));
    }
    if !element.text.trim().is_empty() {
        return Err(build_error(
            element,
            "Splitter content must use SplitterPanel children",
        ));
    }
    element
        .children
        .iter()
        .map(|panel| {
            if panel.tag != "SplitterPanel"
                || panel.children.len() != 1
                || !panel.text.trim().is_empty()
            {
                return Err(build_error(
                    panel,
                    "SplitterPanel must contain exactly one Widget child",
                ));
            }
            for field in panel.attributes.keys() {
                if !matches!(
                    field.as_str(),
                    "size" | "default-size" | "min" | "max" | "resizable" | "collapsible"
                ) {
                    return Err(build_error(
                        panel,
                        format!("unsupported SplitterPanel attribute '{field}'"),
                    ));
                }
            }
            if panel.attribute("size").is_some() && panel.attribute("default-size").is_some() {
                return Err(build_error(
                    panel,
                    "use only one of size or default-size; both are initial sizes",
                ));
            }
            let size = |name| -> Result<Option<SplitterSize>, DeclarativeError> {
                panel
                    .attribute(name)
                    .map(|value| {
                        bounded_segmented_text(value, panel, name)?;
                        SplitterSize::parse(value)
                            .map_err(|error| build_error(panel, format!("{name}: {error}")))
                    })
                    .transpose()
            };
            let config = SplitterPanelConfig {
                default_size: size("default-size")?.or(size("size")?),
                min: size("min")?.unwrap_or(SplitterSize::Pixels(0.)),
                max: size("max")?,
                resizable: splitter_bool(panel.attribute("resizable"), panel, "resizable", true)?,
                collapsible: splitter_bool(
                    panel.attribute("collapsible"),
                    panel,
                    "collapsible",
                    false,
                )?,
            };
            config
                .validate()
                .map_err(|error| build_error(panel, error.to_string()))?;
            Ok(config)
        })
        .collect()
}

/// 纯检查 Splitter 属性允许列表及面板数量、尺寸合同，未通过时不构建 Widget。
pub(in crate::declarative::builder) fn validate_splitter_properties(
    element: &UiElement,
) -> Result<(), DeclarativeError> {
    for field in element.attributes.keys() {
        if !matches!(field.as_str(), "id" | "class" | "style")
            && !field.starts_with("slot-")
            && !styles::supported_fields("Splitter").contains(&field.as_str())
        {
            return Err(build_error(
                element,
                format!("unsupported Splitter attribute '{field}'"),
            ));
        }
    }
    splitter_parameters(element, &ResolvedStyle::default())?;
    splitter_panel_configs(element)?;
    Ok(())
}

impl Builder<'_> {
    /// 构建一个内容子树及可见性包装；隐藏／折叠状态不丢弃内容身份。
    pub(in crate::declarative::builder) fn build_visibility(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        _style: &ResolvedStyle,
    ) -> Result<crate::Visibility, DeclarativeError> {
        let mut visibility = self.visibility_fields(element)?;
        visibility.set_child(self.build_element(only_child_in(element, children)?)?);
        Ok(visibility)
    }

    pub(in crate::declarative::builder) fn visibility_fields(
        &self,
        element: &UiElement,
    ) -> Result<crate::Visibility, DeclarativeError> {
        let state = match element.attribute("state").unwrap_or("visible") {
            "visible" => crate::WidgetVisibility::Visible,
            "hidden" => crate::WidgetVisibility::Hidden,
            "collapsed" => crate::WidgetVisibility::Collapsed,
            _ => {
                return Err(build_error(
                    element,
                    "state must be visible, hidden or collapsed",
                ));
            }
        };
        Ok(crate::Visibility::new(state))
    }

    /// 先解析锚点 Slot，再构建并挂载子控件，登记父拥有的 Slot 主题来源。
    pub(in crate::declarative::builder) fn build_anchor_panel(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<crate::AnchorPanel, DeclarativeError> {
        let mut panel = crate::AnchorPanel::new();
        if let Some(value) = property(element, style, "padding") {
            panel
                .set_padding(layout_slots::parse_insets(element, "padding", value)?)
                .map_err(|error| build_error(element, error.to_string()))?;
        }
        for source_child in children {
            let child = self.resolve_layout_attributes(source_child)?;
            let slot = layout_slots::parse_anchor_slot(&child)?;
            let widget = self.build_element(source_child)?;
            self.register_slot_style(
                source_child,
                panel.id(),
                widget.as_ref(),
                SlotParentKind::Anchor,
            )?;
            panel
                .add_child(widget, slot)
                .map_err(|error| build_error(&child, error.to_string()))?;
        }
        Ok(panel)
    }

    /// 构建局部叠放容器并校验子 Slot；此布局不注册全局浮层。
    pub(in crate::declarative::builder) fn build_overlay_panel(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<crate::OverlayPanel, DeclarativeError> {
        let mut panel = crate::OverlayPanel::new();
        if let Some(value) = property(element, style, "padding") {
            panel
                .set_padding(layout_slots::parse_insets(element, "padding", value)?)
                .map_err(|error| build_error(element, error.to_string()))?;
        }
        for source_child in children {
            let child = self.resolve_layout_attributes(source_child)?;
            let slot = layout_slots::parse_overlay_slot(&child)?;
            let widget = self.build_element(source_child)?;
            self.register_slot_style(
                source_child,
                panel.id(),
                widget.as_ref(),
                SlotParentKind::Overlay,
            )?;
            panel
                .add_child(widget, slot)
                .map_err(|error| build_error(&child, error.to_string()))?;
        }
        Ok(panel)
    }

    /// 要求唯一 Content 和可选 GlobalOverlays；全局区域只接受 Overlay 布局参与者。
    pub(in crate::declarative::builder) fn build_application_layer_host(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        _style: &ResolvedStyle,
    ) -> Result<ApplicationLayerHost, DeclarativeError> {
        let mut content = None;
        let mut global_overlays = None;
        for region in children {
            match region.tag.as_str() {
                "Content" if content.is_none() => content = Some(region),
                "GlobalOverlays" if global_overlays.is_none() => global_overlays = Some(region),
                "Content" | "GlobalOverlays" => {
                    return Err(build_error(
                        region,
                        format!("ApplicationLayerHost has duplicate {} region", region.tag),
                    ));
                }
                other => {
                    return Err(build_error(
                        region,
                        format!(
                            "ApplicationLayerHost child must be Content or GlobalOverlays, got '{other}'"
                        ),
                    ));
                }
            }
        }
        let content = content.ok_or_else(|| {
            build_error(element, "ApplicationLayerHost requires one Content region")
        })?;
        let mut host = ApplicationLayerHost::new(self.build_element(only_child(content)?)?);
        if let Some(overlays) = global_overlays {
            for child in &overlays.children {
                let overlay = self.build_element(child)?;
                if overlay.layout_participation() != LayoutParticipation::Overlay {
                    return Err(build_error(
                        child,
                        "GlobalOverlays children must use LayoutParticipation::Overlay",
                    ));
                }
                host.add_global_overlay(overlay)
                    .map_err(|error| build_error(child, error))?;
            }
        }
        Ok(host)
    }

    /// 构建垂直流容器及其子树，解析间距和可选滚动配置。
    pub(in crate::declarative::builder) fn build_panel(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<Panel, DeclarativeError> {
        let mut panel = Panel::new();
        panel.set_padding(number(element, style, "padding")?.unwrap_or(12.0));
        panel.set_spacing(number(element, style, "spacing")?.unwrap_or(8.0));
        if has_any_property(
            element,
            style,
            &[
                "background",
                "border-color",
                "border-width",
                "corner-radius",
            ],
        ) {
            styles::apply_panel_style(element, style, panel.style_mut())?;
        }
        for child in children {
            panel.add_child(self.build_element(child)?);
        }
        Ok(panel)
    }

    /// 以唯一内容创建 CPU 网格缓存容器；不创建离屏 GPU 纹理。
    #[cfg(feature = "retainer")]
    pub(in crate::declarative::builder) fn build_retainer(
        &mut self,
        element: &UiElement,
    ) -> Result<RetainerPanel, DeclarativeError> {
        let content = self.build_element(only_child(element)?)?;
        let mut retainer = RetainerPanel::new(content);
        if let Some(clip) = bool_attribute(element, "clip-content")? {
            retainer.set_clip_content(clip);
        }
        Ok(retainer)
    }

    /// 将唯一内容放入滚动视口，解析滚动方向、padding 和背景。
    pub(in crate::declarative::builder) fn build_scroll_view(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<ScrollView, DeclarativeError> {
        let content = self.build_element(only_child_in(element, children)?)?;
        let mut scroll = self.scroll_fields(element, style)?;
        scroll.set_content(content);
        Ok(scroll)
    }

    pub(in crate::declarative::builder) fn scroll_fields(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<ScrollView, DeclarativeError> {
        let mut scroll = ScrollView::new();
        scroll.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(8.0)));
        scroll.set_allow_horizontal_scroll(
            bool_property(element, style, "horizontal-scroll")?.unwrap_or(true),
        );
        scroll.set_allow_vertical_scroll(
            bool_property(element, style, "vertical-scroll")?.unwrap_or(true),
        );
        Ok(scroll)
    }

    /// 解析停靠区域与尺寸后构建内容，校验区域 Slot 并登记主题来源。
    pub(in crate::declarative::builder) fn build_dock(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<DockPanel, DeclarativeError> {
        let mut dock = DockPanel::new();
        if has_any_property(
            element,
            style,
            &[
                "padding",
                "background",
                "border-color",
                "border-width",
                "corner-radius",
                "splitter-size",
                "splitter-highlight-size",
                "splitter-hit-extend",
                "splitter-color",
                "splitter-hover-color",
                "splitter-active-color",
            ],
        ) {
            styles::apply_dock_style(element, style, dock.style_mut())?;
        }

        if let Some(padding) = layout_slots::container_padding(element, style)?
            && property(element, style, "padding")
                .is_some_and(|raw| raw.split_whitespace().count() == 4)
        {
            dock.set_padding(padding)
                .map_err(|error| build_error(element, error.to_string()))?;
        }
        for region in children {
            let resolved_region = self.resolve_layout_attributes(region)?;
            if resolved_region
                .attributes
                .keys()
                .any(|field| field.starts_with("slot-"))
            {
                return Err(build_error(
                    region,
                    "Slot fields belong to the region's child widget, not the structural Dock region",
                ));
            }
            let dock_region = match region.tag.as_str() {
                "Top" => crate::DockRegion::Top,
                "Bottom" => crate::DockRegion::Bottom,
                "Left" => crate::DockRegion::Left,
                "Right" => crate::DockRegion::Right,
                "Center" => crate::DockRegion::Center,
                tag => {
                    return Err(build_error(
                        element,
                        format!("DockPanel child must be Top/Bottom/Left/Right/Center, got {tag}"),
                    ));
                }
            };
            let child = only_child(region)?;
            let resolved = self.resolve_layout_attributes(child)?;
            let widget = self.build_element(child)?;
            let slot = if resolved
                .attributes
                .keys()
                .any(|field| field.starts_with("slot-"))
            {
                self.register_slot_style(child, dock.id(), widget.as_ref(), SlotParentKind::Dock)?;
                Some(layout_slots::parse_overlay_slot(&resolved)?)
            } else {
                None
            };
            if dock_region == crate::DockRegion::Center {
                if let Some(slot) = slot {
                    dock.set_center_widget_with_slot(widget, slot)
                        .map_err(|error| build_error(child, error.to_string()))?;
                } else {
                    dock.set_center_widget(widget);
                }
            } else {
                let item = build_dock_item(region, widget)?;
                if let Some(slot) = slot {
                    dock.set_item_with_slot(dock_region, item, slot)
                        .map_err(|error| build_error(child, error.to_string()))?;
                } else {
                    match dock_region {
                        crate::DockRegion::Top => {
                            dock.set_top(item);
                        }
                        crate::DockRegion::Bottom => {
                            dock.set_bottom(item);
                        }
                        crate::DockRegion::Left => {
                            dock.set_left(item);
                        }
                        crate::DockRegion::Right => {
                            dock.set_right(item);
                        }
                        crate::DockRegion::Center => unreachable!(),
                    }
                }
            }
        }
        Ok(dock)
    }

    /// 按垂直方向校验 LinearSlot 与主轴冲突，再挂载保留式子控件。
    pub(in crate::declarative::builder) fn build_vbox(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<VBox, DeclarativeError> {
        let mut box_layout = VBox::new();
        if let Some(value) = property(element, style, "padding")
            && value.split_whitespace().count() == 4
        {
            box_layout
                .set_padding_insets(layout_slots::parse_insets(element, "padding", value)?)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            box_layout.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        }
        if property(element, style, "gap").is_some()
            && property(element, style, "spacing").is_some()
        {
            return Err(build_error(
                element,
                "gap and spacing cannot both be specified",
            ));
        }
        if let Some(gap) = number(element, style, "gap")? {
            box_layout
                .set_gap(gap)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            box_layout.set_spacing(number(element, style, "spacing")?.unwrap_or(8.0));
        }
        if let Some(value) = property(element, style, "distribution") {
            let distribution = match value {
                "start" => crate::LinearDistribution::Start,
                "center" => crate::LinearDistribution::Center,
                "end" => crate::LinearDistribution::End,
                "space-between" => crate::LinearDistribution::SpaceBetween,
                _ => {
                    return Err(build_error(
                        element,
                        "distribution must be start, center, end or space-between",
                    ));
                }
            };
            box_layout.set_distribution(distribution);
        }
        let default_cross_align = property(element, style, "cross-align")
            .map(|value| match value {
                "start" => Ok(crate::Align::Start),
                "center" => Ok(crate::Align::Center),
                "end" => Ok(crate::Align::End),
                "stretch" => Ok(crate::Align::Stretch),
                _ => Err(build_error(
                    element,
                    "cross-align must be start, center, end or stretch",
                )),
            })
            .transpose()?;
        for source_child in children {
            let child = self.resolve_layout_attributes(source_child)?;
            let widget = self.build_element(source_child)?;
            let has_slot_attrs = child
                .attributes
                .keys()
                .any(|name| name.starts_with("slot-"));
            if has_slot_attrs || default_cross_align.is_some() {
                let mut slot = if has_slot_attrs {
                    layout_slots::parse_linear_slot(&child)?
                } else {
                    crate::LinearSlot::default()
                };
                if !child.attributes.contains_key("slot-cross-align")
                    && let Some(align) = default_cross_align
                {
                    slot.cross_align = align;
                }
                if has_slot_attrs {
                    self.register_slot_style(
                        source_child,
                        box_layout.id(),
                        widget.as_ref(),
                        SlotParentKind::VerticalLinear,
                    )?;
                }
                box_layout
                    .add_child_with_slot(widget, slot)
                    .map_err(|error| build_error(&child, error.to_string()))?;
            } else {
                box_layout.add_child(widget);
            }
        }
        Ok(box_layout)
    }

    /// 按水平方向校验 LinearSlot 与主轴冲突，再挂载保留式子控件。
    pub(in crate::declarative::builder) fn build_hbox(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<HBox, DeclarativeError> {
        let mut box_layout = HBox::new();
        if let Some(value) = property(element, style, "padding")
            && value.split_whitespace().count() == 4
        {
            box_layout
                .set_padding_insets(layout_slots::parse_insets(element, "padding", value)?)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            box_layout.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        }
        if property(element, style, "gap").is_some()
            && property(element, style, "spacing").is_some()
        {
            return Err(build_error(
                element,
                "gap and spacing cannot both be specified",
            ));
        }
        if let Some(gap) = number(element, style, "gap")? {
            box_layout
                .set_gap(gap)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            box_layout.set_spacing(number(element, style, "spacing")?.unwrap_or(8.0));
        }
        if let Some(value) = property(element, style, "distribution") {
            let distribution = match value {
                "start" => crate::LinearDistribution::Start,
                "center" => crate::LinearDistribution::Center,
                "end" => crate::LinearDistribution::End,
                "space-between" => crate::LinearDistribution::SpaceBetween,
                _ => {
                    return Err(build_error(
                        element,
                        "distribution must be start, center, end or space-between",
                    ));
                }
            };
            box_layout.set_distribution(distribution);
        }
        let default_cross_align = property(element, style, "cross-align")
            .map(|value| match value {
                "start" => Ok(crate::Align::Start),
                "center" => Ok(crate::Align::Center),
                "end" => Ok(crate::Align::End),
                "stretch" => Ok(crate::Align::Stretch),
                _ => Err(build_error(
                    element,
                    "cross-align must be start, center, end or stretch",
                )),
            })
            .transpose()?;
        for source_child in children {
            let child = self.resolve_layout_attributes(source_child)?;
            let widget = self.build_element(source_child)?;
            let has_slot_attrs = child
                .attributes
                .keys()
                .any(|name| name.starts_with("slot-"));
            if has_slot_attrs || default_cross_align.is_some() {
                let mut slot = if has_slot_attrs {
                    layout_slots::parse_linear_slot(&child)?
                } else {
                    crate::LinearSlot::default()
                };
                if !child.attributes.contains_key("slot-cross-align")
                    && let Some(align) = default_cross_align
                {
                    slot.cross_align = align;
                }
                if has_slot_attrs {
                    self.register_slot_style(
                        source_child,
                        box_layout.id(),
                        widget.as_ref(),
                        SlotParentKind::HorizontalLinear,
                    )?;
                }
                box_layout
                    .add_child_with_slot(widget, slot)
                    .map_err(|error| build_error(&child, error.to_string()))?;
            } else {
                box_layout.add_child(widget);
            }
        }
        Ok(box_layout)
    }

    /// 构建约束内换行容器，解析公共 ItemLayout 与间距，不将子节点变成浮层。
    pub(in crate::declarative::builder) fn build_wrap_box(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<WrapBox, DeclarativeError> {
        let mut wrap = WrapBox::new();
        if let Some(padding) = layout_slots::container_padding(element, style)?
            && property(element, style, "padding")
                .is_some_and(|raw| raw.split_whitespace().count() == 4)
        {
            wrap.set_padding_insets(padding)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            wrap.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        }
        if let Some(gap) = layout_slots::container_gap(element, style)? {
            wrap.set_gap(gap)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            wrap.set_spacing(
                layout_slots::nonnegative_vector(element, style, "spacing")?
                    .unwrap_or(Vec2::splat(8.0)),
            );
        }
        for child in children {
            let resolved = self.resolve_layout_attributes(child)?;
            let widget = self.build_element(child)?;
            if resolved
                .attributes
                .keys()
                .any(|field| field.starts_with("slot-"))
            {
                let slot = layout_slots::parse_item_slot(&resolved)?;
                self.register_slot_style(child, wrap.id(), widget.as_ref(), SlotParentKind::Wrap)?;
                wrap.add_child_with_slot(widget, slot)
                    .map_err(|error| build_error(child, error.to_string()))?;
            } else {
                wrap.add_child(widget);
            }
        }
        Ok(wrap)
    }

    /// 解析网格单元与行列位置，按实际单元尺寸校验子 OverlaySlot。
    pub(in crate::declarative::builder) fn build_grid(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<GridPanel, DeclarativeError> {
        let mut grid = GridPanel::new();
        if let Some(padding) = layout_slots::container_padding(element, style)?
            && property(element, style, "padding")
                .is_some_and(|raw| raw.split_whitespace().count() == 4)
        {
            grid.set_padding_insets(padding)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            grid.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        }
        let gap = layout_slots::container_gap(element, style)?;
        grid.set_spacing(
            gap.or(layout_slots::nonnegative_vector(element, style, "spacing")?)
                .unwrap_or(Vec2::splat(12.0)),
        );
        grid.set_cell_size(layout_slots::nonnegative_vector(
            element,
            style,
            "cell-size",
        )?)
        .map_err(|error| build_error(element, error.to_string()))?;
        for child in children {
            layout_slots::validate_grid_indices(child)?;
            let row = usize_attribute(child, "row")?.unwrap_or(0);
            let column = usize_attribute(child, "column")?.unwrap_or(0);
            let resolved = self.resolve_layout_attributes(child)?;
            let widget = self.build_element(child)?;
            if resolved
                .attributes
                .keys()
                .any(|field| field.starts_with("slot-"))
            {
                let slot = layout_slots::parse_overlay_slot(&resolved)?;
                layout_slots::validate_grid_slot_basis(&resolved, &slot, grid.cell_size())?;
                self.register_slot_style(child, grid.id(), widget.as_ref(), SlotParentKind::Grid)?;
                grid.add_child_box_with_slot(widget, row, column, slot)
                    .map_err(|error| build_error(child, error.to_string()))?;
            } else {
                grid.add_child_box(widget, row, column);
            }
        }
        Ok(grid)
    }

    /// 构建等分网格并校验列数、单元尺寸及子 Slot 的尺寸基准。
    pub(in crate::declarative::builder) fn build_uniform_grid(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<UniformGridPanel, DeclarativeError> {
        let mut grid = UniformGridPanel::new();
        if let Some(padding) = layout_slots::container_padding(element, style)?
            && property(element, style, "padding")
                .is_some_and(|raw| raw.split_whitespace().count() == 4)
        {
            grid.set_padding_insets(padding)
                .map_err(|error| build_error(element, error.to_string()))?;
        } else {
            grid.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        }
        let gap = layout_slots::container_gap(element, style)?;
        grid.set_spacing(
            gap.or(layout_slots::nonnegative_vector(element, style, "spacing")?)
                .unwrap_or(Vec2::splat(12.0)),
        );
        grid.set_cell_size(layout_slots::nonnegative_vector(
            element,
            style,
            "cell-size",
        )?)
        .map_err(|error| build_error(element, error.to_string()))?;
        let columns = layout_slots::uniform_columns(element)?;
        for (index, child) in children.iter().enumerate() {
            layout_slots::validate_grid_indices(child)?;
            let row = usize_attribute(child, "row")?.unwrap_or(index / columns);
            let column = usize_attribute(child, "column")?.unwrap_or(index % columns);
            let resolved = self.resolve_layout_attributes(child)?;
            let widget = self.build_element(child)?;
            if resolved
                .attributes
                .keys()
                .any(|field| field.starts_with("slot-"))
            {
                let slot = layout_slots::parse_overlay_slot(&resolved)?;
                layout_slots::validate_grid_slot_basis(&resolved, &slot, grid.cell_size())?;
                self.register_slot_style(child, grid.id(), widget.as_ref(), SlotParentKind::Grid)?;
                grid.add_child_box_with_slot(widget, row, column, slot)
                    .map_err(|error| build_error(child, error.to_string()))?;
            } else {
                grid.add_child_box(widget, row, column);
            }
        }
        Ok(grid)
    }

    /// 创建显式尺寸约束包装器；允许无内容，有内容时通过统一上下文构建。
    pub(in crate::declarative::builder) fn build_size_box(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<SizeBox, DeclarativeError> {
        let mut size_box = SizeBox::new();
        size_box.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(8.0)));
        size_box.set_width(number(element, style, "width")?);
        size_box.set_height(number(element, style, "height")?);
        size_box.set_min_width(number(element, style, "min-width")?);
        size_box.set_min_height(number(element, style, "min-height")?);
        size_box.set_max_width(number(element, style, "max-width")?);
        size_box.set_max_height(number(element, style, "max-height")?);
        if !children.is_empty() {
            size_box.set_child(self.build_element(only_child_in(element, children)?)?);
        }
        Ok(size_box)
    }

    /// 解析边距、装饰画刷与裁剪，包裹唯一内容；图片名称须已登记，错误不返回部分容器。
    pub(in crate::declarative::builder) fn build_frame(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<FrameContainer, DeclarativeError> {
        let child = self.build_element(only_child_in(element, children)?)?;
        Ok(self.frame_fields(element, style)?(child))
    }

    /// Prepare every decoration field independently of the uniquely mounted
    /// content. Validation drops this constructor; the actual build supplies
    /// the real child. Neither path invents a placeholder.
    pub(in crate::declarative::builder) fn frame_fields(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<impl FnOnce(WidgetRef) -> FrameContainer + use<>, DeclarativeError> {
        let role = property(element, style, "frame-role")
            .map(|value| parse_frame_role(value, element))
            .transpose()?;
        let baseline = role.map_or_else(Frame::none, |role| {
            Frame::from_role(role, &Theme::default())
        });
        let inner = margin(element, style, "padding")?;
        let outer = margin(element, style, "outer-margin")?;
        let fill = color(element, style, "background")?;
        let brush = if let Some(name) = property(element, style, "background-image") {
            let resource = self.factories.image_resource(name).ok_or_else(|| {
                build_error(
                    element,
                    format!("background-image '{name}' is not registered"),
                )
            })?;
            let mut slice = property(element, style, "nine-slice")
                .map(|value| parse_nine_slice(value, element, "nine-slice"))
                .transpose()?
                .unwrap_or_default();
            slice.fill_center = bool_property(element, style, "fill-center")?.unwrap_or(true);
            let tint = color(element, style, "image-tint")?
                .flatten()
                .unwrap_or(Color32::white());
            let sdf_range = number(element, style, "sdf-range")?
                .or(resource.sdf_distance_range)
                .filter(|range| range.is_finite() && *range > 0.0);
            if let Some(distance_range) = sdf_range {
                let fill = color(element, style, "sdf-fill")?.flatten().unwrap_or(tint);
                let stroke_color = color(element, style, "sdf-stroke-color")?.flatten();
                let stroke_width = number(element, style, "sdf-stroke-width")?.unwrap_or(0.0);
                let glow_color = color(element, style, "sdf-glow-color")?.flatten();
                let glow_width = number(element, style, "sdf-glow-width")?.unwrap_or(0.0);
                Some(FrameBrush::SdfNineSlice(SdfBrush {
                    image: resource.handle,
                    slice,
                    distance_range,
                    fill,
                    stroke: stroke_color
                        .filter(|_| stroke_width > 0.0)
                        .map(|color| Stroke::new(stroke_width, color)),
                    glow: glow_color
                        .filter(|_| glow_width > 0.0)
                        .map(|color| SdfGlow {
                            color,
                            width: glow_width,
                        }),
                }))
            } else {
                Some(FrameBrush::NineSlice(NineSliceBrush {
                    image: resource.handle,
                    slice,
                    tint,
                }))
            }
        } else {
            None
        };
        let border_color = color(element, style, "border-color")?;
        let border_width = number(element, style, "border-width")?;
        let stroke = if border_color.is_some() || border_width.is_some() {
            let current = baseline.stroke();
            let resolved_color = match border_color {
                Some(color) => color,
                None => current.map(|stroke| stroke.color),
            };
            Some(resolved_color.map(|color| {
                Stroke::new(
                    border_width
                        .or_else(|| current.map(|stroke| stroke.width))
                        .unwrap_or(1.0),
                    color,
                )
            }))
        } else {
            None
        };
        let rounding = number(element, style, "corner-radius")?.map(CornerRadii::same);
        let shadow = if has_any_property(
            element,
            style,
            &[
                "shadow-color",
                "shadow-offset",
                "shadow-blur",
                "shadow-spread",
            ],
        ) {
            let current = baseline.shadow();
            let offset =
                optional_vector(element, style, "shadow-offset")?.unwrap_or(current.offset);
            let color = color(element, style, "shadow-color")?
                .unwrap_or(Some(current.color))
                .unwrap_or(Color32::transparent());
            Some(Shadow {
                offset,
                blur: number(element, style, "shadow-blur")?.unwrap_or(current.blur),
                spread: number(element, style, "shadow-spread")?.unwrap_or(current.spread),
                color,
            })
        } else {
            None
        };
        let effects = crate::declarative::builder::frame_style::parse_surface_effects(
            element,
            style,
            baseline.effects(),
        )?;
        let clip = bool_property(element, style, "clip-content")?.unwrap_or(false);
        Ok(move |child| {
            let mut container = match role {
                Some(role) => FrameContainer::themed(role, child),
                None => FrameContainer::new(Frame::none(), child),
            };
            if let Some(value) = inner {
                container.set_inner_margin(value);
            }
            if let Some(value) = outer {
                container.set_outer_margin(value);
            }
            if let Some(value) = fill {
                container.set_fill(value);
            }
            if let Some(value) = brush {
                container.set_brush(value);
            }
            if let Some(value) = stroke {
                container.set_stroke(value);
            }
            if let Some(value) = rounding {
                container.set_rounding(value);
            }
            if let Some(value) = shadow {
                container.set_shadow(value);
            }
            if let Some(value) = effects {
                container.set_effects(value);
            }
            if clip {
                container.set_clip(FrameClip::FillRect);
            }
            container
        })
    }

    /// 创建局部画布并按 CanvasSlot 挂载多个子控件，支持位置、尺寸与前后层级。
    pub(in crate::declarative::builder) fn build_canvas(
        &mut self,
        element: &UiElement,
        children: &[UiElement],
        style: &ResolvedStyle,
    ) -> Result<Canvas, DeclarativeError> {
        let mut canvas = Canvas::new();
        canvas.set_padding(vector(element, style, "padding")?.unwrap_or(Vec2::splat(12.0)));
        if let Some(size) = optional_vector(element, style, "content-size")? {
            canvas.set_content_size(size);
        }
        if let Some(origin) = optional_vector(element, style, "view-origin")? {
            canvas.set_view_origin(origin);
        }
        if let Some(zoom) = number(element, style, "zoom")? {
            canvas.set_view_zoom(zoom);
        }
        let min_zoom = number(element, style, "min-zoom")?.unwrap_or(0.25);
        let max_zoom = number(element, style, "max-zoom")?.unwrap_or(4.0);
        canvas.set_zoom_limits(min_zoom, max_zoom);
        for source_child in children {
            let child = self.resolve_layout_attributes(source_child)?;
            let slot = layout_slots::parse_canvas_slot(&child)?;
            let widget = self.build_element(source_child)?;
            self.register_slot_style(
                source_child,
                canvas.id(),
                widget.as_ref(),
                SlotParentKind::Canvas,
            )?;
            canvas
                .add_child(widget, slot)
                .map_err(|error| build_error(&child, error.to_string()))?;
        }
        Ok(canvas)
    }

    /// 先校验面板配置与单内容包装，再创建 SplitterPanel 并挂入同一分隔布局。
    pub(in crate::declarative::builder) fn build_splitter(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Splitter, DeclarativeError> {
        validate_splitter_properties(element)?;
        let configs = splitter_panel_configs(element)?;
        let parameters = splitter_parameters(element, style)?;
        let mut target = SplitterStyle::from_theme(self.theme);
        styles::apply_splitter_style(element, style, &mut target)?;
        // 先校验全部包装器与配置，再构建保留式子节点。
        for panel in &element.children {
            let child = self.resolve_layout_attributes(&panel.children[0])?;
            if child
                .attributes
                .keys()
                .any(|field| field.starts_with("slot-"))
            {
                return Err(build_error(
                    panel,
                    "SplitterPanel content has an exact panel rectangle and accepts no parent Slot fields",
                ));
            }
        }
        let mut splitter = Splitter::new();
        parameters.apply(&mut splitter);
        if style.sources().is_empty() {
            // 无样式声明的文档没有适配快照；采用当前初始主题，同时保留 Widget 的正常主题所有权。
            splitter.apply_theme(self.theme);
        } else {
            splitter.set_declarative_style(target);
        }
        for (panel, config) in element.children.iter().zip(configs) {
            let content = self.build_element(&panel.children[0])?;
            splitter
                .push_panel(SplitterPanel::with_widget(content).with_config(config))
                .map_err(|error| build_error(panel, error.to_string()))?;
        }
        Ok(splitter)
    }
}
