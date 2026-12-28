use super::super::*;
use super::strict_segmented_bool;

impl Builder<'_> {
    /// 创建屏幕消息宿主及初始配置，不接管日志、业务事件或项目状态。
    pub(in crate::declarative::builder) fn build_message(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Message, DeclarativeError> {
        let mut message = Message::new();
        if let Some(value) = number(element, style, "duration")? {
            message.set_default_duration(value.max(0.0));
        }
        if let Some(value) = u64_property(element, style, "max-count")? {
            if value == 0 {
                return Err(build_error(element, "max-count must be at least 1"));
            }
            message.set_max_count(value as usize);
        }
        if let Some(value) = number(element, style, "top")? {
            message.set_top(value.max(0.0));
        }
        if has_any_property(element, style, styles::supported_fields("Message")) {
            styles::apply_message_style(element, style, message.style_mut())?;
        }

        let content = property(element, style, "content")
            .or_else(|| (!element.text.trim().is_empty()).then_some(element.text.trim()));
        if let Some(content) = content {
            let kind = match property(element, style, "kind").unwrap_or("info") {
                "info" => MessageKind::Info,
                "success" => MessageKind::Success,
                "warning" => MessageKind::Warning,
                "error" => MessageKind::Error,
                "loading" => MessageKind::Loading,
                value => {
                    return Err(build_error(
                        element,
                        format!("unknown Message kind '{value}'"),
                    ));
                }
            };
            let mut config = MessageConfig::new(content, kind);
            let duration = message.default_duration();
            config.duration = (duration > 0.0).then_some(duration);
            config.key = property(element, style, "key").map(str::to_owned);
            config.closable = bool_property(element, style, "closable")?.unwrap_or(false);
            config.pause_on_hover =
                bool_property(element, style, "pause-on-hover")?.unwrap_or(true);
            message.open(config);
        }
        Ok(message)
    }

    /// 创建文字提示弹层及初始开关；不接受任意 Widget 子内容。
    pub(in crate::declarative::builder) fn build_popover(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Popover, DeclarativeError> {
        let mut popover = Popover::new(element_text(element));
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "padding",
                "background",
                "color",
                "font-size",
                "border-color",
                "border-width",
                "corner-radius",
            ],
        ) {
            styles::apply_popover_style(element, style, popover.style_mut())?;
        }
        popover.set_visible(bool_property(element, style, "open")?.unwrap_or(false));
        Ok(popover)
    }

    /// 构建确认／取消提示文字和初态；业务操作等待宿主消费 Action。
    pub(in crate::declarative::builder) fn build_popconfirm(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Popconfirm, DeclarativeError> {
        let mut popconfirm = Popconfirm::new(element_text(element));
        popconfirm.set_button_labels(
            property(element, style, "confirm-text").unwrap_or("确定"),
            property(element, style, "cancel-text").unwrap_or("取消"),
        );
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "padding",
                "background",
                "color",
                "font-size",
                "border-color",
                "border-width",
                "corner-radius",
            ],
        ) {
            styles::apply_popconfirm_style(element, style, popconfirm.style_mut())?;
        }
        popconfirm.set_visible(bool_property(element, style, "open")?.unwrap_or(false));
        Ok(popconfirm)
    }

    /// 构建唯一内容及模态关闭策略；视口、焦点与命中由 Scene 浮层协议管理。
    pub(in crate::declarative::builder) fn build_modal(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Modal, DeclarativeError> {
        let content = self.build_element(only_child(element)?)?;
        let mut modal = if has_any_property(element, style, &["mask-color", "padding"]) {
            let mut target = ModalStyle::from_theme(&crate::Theme::default());
            if let Some(value) = color(element, style, "mask-color")?.flatten() {
                target.overlay_color = value;
            }
            if let Some(value) = vector(element, style, "padding")? {
                target.content_padding = value;
            }
            Modal::with_style(content, target)
        } else {
            Modal::new(content)
        };
        modal.set_dismiss_on_background(
            bool_property(element, style, "dismiss-on-background")?.unwrap_or(true),
        );
        modal.set_dismiss_on_escape(
            bool_property(element, style, "dismiss-on-escape")?.unwrap_or(true),
        );
        modal.set_visible(bool_property(element, style, "open")?.unwrap_or(false));
        Ok(modal)
    }

    /// 构建浮动窗口、初始几何与内容；移动／缩放仍沿 Widget 正式事件更新布局。
    #[cfg(feature = "floating-window")]
    pub(in crate::declarative::builder) fn build_window(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Window, DeclarativeError> {
        let mut window = Window::new(property(element, style, "title").unwrap_or("Window"));
        if let Some(value) = property(element, style, "subtitle") {
            window.set_subtitle(value);
        }
        if let Some(value) = vector(element, style, "position")? {
            window.set_position(value);
        }
        if let Some(value) = vector(element, style, "size")? {
            window.set_size(value);
        }
        window.set_open(bool_property(element, style, "open")?.unwrap_or(true));
        window.set_closable(bool_property(element, style, "closable")?.unwrap_or(true));
        window.set_maximizable(bool_property(element, style, "maximizable")?.unwrap_or(false));
        window.set_collapsible(bool_property(element, style, "collapsible")?.unwrap_or(true));
        window.set_resizable(bool_property(element, style, "resizable")?.unwrap_or(true));
        window.set_horizontal_scroll(
            bool_property(element, style, "horizontal-scroll")?.unwrap_or(false),
        );
        window
            .set_vertical_scroll(bool_property(element, style, "vertical-scroll")?.unwrap_or(true));
        for child in &element.children {
            window.content_mut().add_child(self.build_element(child)?);
        }
        Ok(window)
    }

    /// 解析方向、尺寸、遮罩和关闭策略并挂载唯一内容；不推动底层普通布局。
    pub(in crate::declarative::builder) fn build_drawer(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Drawer, DeclarativeError> {
        let content = self.build_element(only_child(element)?)?;
        let mut drawer = Drawer::new(content);
        if let Some(value) = property(element, style, "title") {
            drawer.set_title(value);
        }
        if let Some(value) = property(element, style, "placement") {
            drawer.set_placement(match value.to_ascii_lowercase().as_str() {
                "left" => DrawerPlacement::Left,
                "right" => DrawerPlacement::Right,
                "top" => DrawerPlacement::Top,
                "bottom" => DrawerPlacement::Bottom,
                _ => {
                    return Err(build_error(
                        element,
                        format!(
                            "Drawer placement must be left, right, top, or bottom, got '{value}'"
                        ),
                    ));
                }
            });
        }
        if let Some(value) = property(element, style, "size") {
            let size = match value.to_ascii_lowercase().as_str() {
                "default" => Drawer::DEFAULT_SIZE,
                "large" => Drawer::LARGE_SIZE,
                _ => value.parse::<f32>().map_err(|_| {
                    build_error(
                        element,
                        format!("Drawer size must be default, large, or a number, got '{value}'"),
                    )
                })?,
            };
            if !size.is_finite() || size <= 0.0 {
                return Err(build_error(
                    element,
                    "Drawer size must be positive and finite",
                ));
            }
            drawer.set_size(size);
        }
        let _ = drawer.set_open(bool_property(element, style, "open")?.unwrap_or(false));
        drawer.set_mask(bool_property(element, style, "mask")?.unwrap_or(true));
        drawer.set_mask_closable(bool_property(element, style, "mask-closable")?.unwrap_or(true));
        drawer.set_dismiss_on_escape(bool_property(element, style, "keyboard")?.unwrap_or(true));
        drawer.set_closable(bool_property(element, style, "closable")?.unwrap_or(true));

        if has_any_property(
            element,
            style,
            &[
                "background",
                "mask-color",
                "border-color",
                "border-width",
                "color",
                "font-size",
                "content-padding",
                "padding",
                "header-height",
                "close-color",
                "close-hover-background",
                "corner-radius",
            ],
        ) {
            styles::apply_drawer_style(element, style, drawer.style_mut())?;
        }
        Ok(drawer)
    }

    /// 解析稳定非空唯一 key 的路径条目；不将路径文本解析为项目导航命令。
    pub(in crate::declarative::builder) fn build_breadcrumb(
        &mut self,
        element: &UiElement,
        _style: &ResolvedStyle,
    ) -> Result<Breadcrumb, DeclarativeError> {
        let mut keys = HashSet::new();
        let mut items = Vec::new();
        for child in &element.children {
            if child.tag != "BreadcrumbItem" || !child.children.is_empty() {
                return Err(build_error(
                    child,
                    "Breadcrumb accepts only leaf BreadcrumbItem entries",
                ));
            }
            let key = child
                .attribute("key")
                .filter(|key| !key.trim().is_empty())
                .ok_or_else(|| {
                    build_error(child, "BreadcrumbItem requires a non-empty stable key")
                })?;
            if !keys.insert(key) {
                return Err(build_error(
                    child,
                    format!("duplicate BreadcrumbItem key '{key}'"),
                ));
            }
            let label = child
                .attribute("label")
                .ok_or_else(|| build_error(child, "BreadcrumbItem requires label"))?;
            items.push(
                BreadcrumbItem::new(crate::UiSelectionKey::Text(key.to_owned()), label)
                    .with_enabled(bool_attribute(child, "enabled")?.unwrap_or(true)),
            );
        }
        let mut breadcrumb = Breadcrumb::new(items);
        breadcrumb.set_enabled(bool_attribute(element, "enabled")?.unwrap_or(true));
        Ok(breadcrumb)
    }

    /// 解析 Tab 包装器和稳定页面 key，每页恰好一个内容 Widget；切换保留内容对象。
    pub(in crate::declarative::builder) fn build_tab_view(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<TabView, DeclarativeError> {
        let mut tabs = TabView::new();
        if has_any_property(
            element,
            style,
            &[
                "outer-padding",
                "tab-padding",
                "tab-spacing",
                "bar-background",
                "bar-content-gap",
                "font-size",
                "tab-min-width",
                "tab-bar-height",
                "tab-vertical-inset",
                "active-tab-color",
                "inactive-tab-color",
                "hover-tab-color",
                "active-text-color",
                "inactive-text-color",
                "hover-text-color",
                "content-padding",
                "background",
                "border-color",
                "border-width",
            ],
        ) {
            styles::apply_tab_view_style(element, style, tabs.style_mut())?;
        }
        let tab_bar = property(element, style, "tab-bar").unwrap_or("visible");
        tabs.set_tab_bar_visibility(match tab_bar {
            "visible" => TabBarVisibility::Visible,
            "hidden" => TabBarVisibility::Hidden,
            value => {
                return Err(build_error(
                    element,
                    format!("TabView 'tab-bar' must be visible or hidden, got '{value}'"),
                ));
            }
        });

        for page in &element.children {
            if page.tag != "Tab" {
                return Err(build_error(element, "TabView only accepts Tab children"));
            }
            reject_item_binding(page)?;
            let title = page.attribute("title").or_else(|| page.attribute("text"));
            let title = title.ok_or_else(|| build_error(page, "Tab requires a title"))?;
            let content = only_child(page)?;
            let mut tab = TabPage::with_widget(title, self.build_element(content)?);
            if let Some(value) = page.attribute("icon-ref") {
                tab.set_icon_ref(parse_icon_reference(value, page, "icon-ref")?);
            }
            if let Some(closable) = bool_attribute(page, "closable")? {
                tab.set_closable(closable);
            }
            if let Some(disabled) = bool_attribute(page, "disabled")? {
                tab.set_enabled(!disabled);
            }
            if let Some(key) = page.attribute("key") {
                if tabs.pages().iter().any(|page| page.key() == Some(key)) {
                    return Err(build_error(page, format!("duplicate Tab key '{key}'")));
                }
                tab.set_key(Some(key.to_owned()));
            }
            tabs.push_page(tab);
        }
        if let Some(selected_key) = property(element, style, "selected-key") {
            if !tabs.set_active_key(selected_key) {
                return Err(build_error(
                    element,
                    format!("selected-key '{selected_key}' does not name a Tab"),
                ));
            }
        } else if let Some(selected) = usize_attribute(element, "selected")?
            && let Some(page) = tabs.pages().get(selected)
        {
            tabs.set_active(page.id());
        }
        tabs.set_enabled(!bool_property(element, style, "disabled")?.unwrap_or(false));
        Ok(tabs)
    }

    /// 解析折叠项及可选 HeaderExtra／Content，校验 key、槽宽和互斥语法后挂载内容。
    pub(in crate::declarative::builder) fn build_collapse(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Collapse, DeclarativeError> {
        let mut collapse = Collapse::new();
        collapse.set_accordion(bool_property(element, style, "accordion")?.unwrap_or(false));
        collapse.set_bordered(bool_property(element, style, "bordered")?.unwrap_or(true));
        collapse.set_ghost(bool_property(element, style, "ghost")?.unwrap_or(false));
        collapse.set_size(match property(element, style, "size").unwrap_or("medium") {
            "small" => CollapseSize::Small,
            "medium" => CollapseSize::Medium,
            "large" => CollapseSize::Large,
            value => {
                return Err(build_error(
                    element,
                    format!("Collapse 'size' must be small, medium, or large, got '{value}'"),
                ));
            }
        });

        if has_any_property(element, style, styles::supported_fields("Collapse")) {
            styles::apply_collapse_style(element, style, collapse.style_mut())?;
        }

        for child in &element.children {
            if child.tag != "CollapseItem" {
                return Err(build_error(
                    child,
                    "Collapse children must be CollapseItem elements",
                ));
            }
            let key = child
                .attribute("key")
                .ok_or_else(|| build_error(child, "CollapseItem requires a key"))?;
            let label = child
                .attribute("label")
                .or_else(|| child.attribute("title"))
                .ok_or_else(|| build_error(child, "CollapseItem requires a label"))?;
            let (content_element, header_extra) = if child
                .children
                .iter()
                .any(|element| element.tag == "HeaderExtra")
            {
                if child.children.len() != 2
                    || child
                        .children
                        .iter()
                        .filter(|element| element.tag == "HeaderExtra")
                        .count()
                        != 1
                    || child
                        .children
                        .iter()
                        .filter(|element| element.tag == "Content")
                        .count()
                        != 1
                {
                    return Err(build_error(
                        child,
                        "CollapseItem with HeaderExtra requires exactly one HeaderExtra and one Content",
                    ));
                }
                let (Some(header), Some(content)) = (
                    child
                        .children
                        .iter()
                        .find(|element| element.tag == "HeaderExtra"),
                    child
                        .children
                        .iter()
                        .find(|element| element.tag == "Content"),
                ) else {
                    return Err(build_error(
                        child,
                        "CollapseItem with HeaderExtra requires exactly one HeaderExtra and one Content",
                    ));
                };
                (only_child(content)?, Some(header))
            } else {
                (only_child(child)?, None)
            };
            let content = self.build_element(content_element)?;
            let mut item = CollapseItem::with_widget(key, label, content)
                .with_expanded(bool_attribute(child, "expanded")?.unwrap_or(false));
            if let Some(header) = header_extra {
                if child.attribute("extra").is_some() {
                    return Err(build_error(
                        child,
                        "CollapseItem extra text and HeaderExtra are mutually exclusive",
                    ));
                }
                let start = float_attribute(header, "start")?.ok_or_else(|| {
                    build_error(
                        header,
                        "HeaderExtra requires start to reserve the disclosure label",
                    )
                })?;
                let end = float_attribute(header, "end")?.unwrap_or(0.0);
                if start < 0.0 || end < 0.0 {
                    return Err(build_error(
                        header,
                        "HeaderExtra start/end must be nonnegative",
                    ));
                }
                item.set_header_extra(self.build_element(only_child(header)?)?, start, end);
            }
            if let Some(extra) = child.attribute("extra") {
                item.set_extra(extra);
            }
            item.set_icon_ref(parse_registered_header_icon(child)?);
            if let Some(path) = child.attribute("icon-path") {
                let mode = match child.attribute("icon-mode").unwrap_or("fill") {
                    "fill" => CollapseIconMode::Fill,
                    "stroke" => CollapseIconMode::Stroke {
                        width: child
                            .attribute("icon-stroke-width")
                            .map(|value| parse_number(value, child, "icon-stroke-width"))
                            .transpose()?
                            .unwrap_or(1.5),
                    },
                    value => {
                        return Err(build_error(
                            child,
                            format!(
                                "CollapseItem 'icon-mode' must be fill or stroke, got '{value}'"
                            ),
                        ));
                    }
                };
                item.set_svg_icon(Some(parse_simple_svg_icon(
                    child,
                    path,
                    child.attribute("icon-view-box").unwrap_or("0 0 24 24"),
                    child.attribute("icon-mode").unwrap_or("fill"),
                    match mode {
                        CollapseIconMode::Fill => 1.5,
                        CollapseIconMode::Stroke { width } => width,
                    },
                )?));
                item.set_icon_mode(mode);
            }
            let show_arrow = bool_attribute(child, "show-arrow")?.unwrap_or(true);
            let trigger = if bool_attribute(child, "disabled")?.unwrap_or(false) {
                CollapseTrigger::Disabled
            } else {
                match child.attribute("collapsible").unwrap_or("header") {
                    "header" => CollapseTrigger::Header,
                    "icon" => CollapseTrigger::Icon,
                    "disabled" => CollapseTrigger::Disabled,
                    value => {
                        return Err(build_error(
                            child,
                            format!(
                                "CollapseItem 'collapsible' must be header, icon, or disabled, got '{value}'"
                            ),
                        ));
                    }
                }
            };
            if !show_arrow && trigger == CollapseTrigger::Icon {
                return Err(build_error(
                    child,
                    "CollapseItem cannot use collapsible='icon' when show-arrow='false'",
                ));
            }
            item.set_trigger(trigger);
            item.set_show_arrow(show_arrow);
            collapse
                .add_item(item)
                .map_err(|error| build_error(child, error.to_string()))?;
        }

        if let Some(keys) = element
            .attribute("active-keys")
            .or_else(|| element.attribute("default-active-key"))
        {
            collapse.set_active_keys(keys.split(',').map(str::trim).filter(|key| !key.is_empty()));
        }
        Ok(collapse)
    }

    /// 解析 MenuEntry 数据、模式和初始选择；selected-key 必须指向可选择叶子。
    pub(in crate::declarative::builder) fn build_menu(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Menu, DeclarativeError> {
        let mut menu = Menu::new();
        let mode = element.attribute("mode").unwrap_or("vertical");
        menu.set_mode(match mode {
            "horizontal" => MenuMode::Horizontal,
            "vertical" => MenuMode::Vertical,
            "inline" => MenuMode::Inline,
            _ => {
                return Err(build_error(
                    element,
                    "Menu 'mode' must be horizontal, vertical, or inline",
                ));
            }
        });
        if let Some(selectable) = bool_attribute(element, "selectable")? {
            menu.set_selectable(selectable);
        }

        if has_any_property(element, style, styles::supported_fields("Menu")) {
            styles::apply_menu_style(element, style, menu.style_mut())?;
        }

        for child in &element.children {
            let entry = parse_menu_entry(child)?;
            menu.push(entry)
                .map_err(|error| build_error(child, error.to_string()))?;
        }
        if let Some(selected) = element.attribute("selected-key") {
            menu.set_selected_key(Some(selected));
            if menu.selected_key() != Some(selected) {
                return Err(build_error(
                    element,
                    format!("selected-key '{selected}' does not name a selectable MenuItem"),
                ));
            }
        }
        Ok(menu)
    }

    /// 解析触发文字、菜单数据和浮层配置；选择动作通过控件 key 报告给应用。
    pub(in crate::declarative::builder) fn build_dropdown(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Dropdown, DeclarativeError> {
        let label = element
            .attribute("label")
            .ok_or_else(|| build_error(element, "Dropdown requires a label"))?;
        let mut dropdown = Dropdown::new(label);
        dropdown.set_trigger(match element.attribute("trigger").unwrap_or("click") {
            "click" => DropdownTrigger::Click,
            "hover" => DropdownTrigger::Hover,
            "manual" => DropdownTrigger::Manual,
            _ => {
                return Err(build_error(
                    element,
                    "Dropdown 'trigger' must be click, hover, or manual",
                ));
            }
        });
        dropdown.set_placement(parse_dropdown_placement(
            element.attribute("placement").unwrap_or("bottom-left"),
            element,
        )?);
        dropdown.set_disabled(bool_attribute(element, "disabled")?.unwrap_or(false));
        dropdown.set_close_on_select(bool_attribute(element, "close-on-select")?.unwrap_or(true));
        dropdown.set_auto_adjust_overflow(
            bool_attribute(element, "auto-adjust-overflow")?.unwrap_or(true),
        );
        dropdown.set_arrow(bool_attribute(element, "arrow")?.unwrap_or(false));

        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "padding",
                "font-size",
                "color",
                "disabled-color",
                "background",
                "hover-background",
                "open-background",
                "disabled-background",
                "border-color",
                "border-width",
                "corner-radius",
                "popup-min-width",
                "popup-offset",
                "arrow-size",
                "chevron-size",
            ],
        ) {
            styles::apply_dropdown_style(element, style, dropdown.style_mut())?;
        }

        if has_any_property(
            element,
            style,
            &[
                "popup-background",
                "popup-border-color",
                "popup-color",
                "popup-hover-background",
                "popup-hover-color",
                "popup-danger-color",
                "popup-padding",
                "popup-item-padding",
                "popup-item-height",
                "popup-item-corner-radius",
                "popup-corner-radius",
                "popup-font-size",
            ],
        ) {
            styles::apply_dropdown_menu_style(element, style, dropdown.menu_mut().style_mut())?;
        }

        for child in &element.children {
            let entry = parse_menu_entry(child)?;
            dropdown
                .push(entry)
                .map_err(|error| build_error(child, error.to_string()))?;
        }
        if bool_attribute(element, "open")?.unwrap_or(false) {
            dropdown.set_open(true);
        }
        Ok(dropdown)
    }

    /// 构建经纯参数校验的有界级联菜单，条目保留业务key与稳定输出身份。
    pub(in crate::declarative::builder) fn build_context_menu(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<ContextMenu, DeclarativeError> {
        validate_context_menu_properties(element)?;
        let mut menu = ContextMenu::themed();
        menu.set_global_overlay(bool_property(element, style, "global-overlay")?.unwrap_or(false));
        let items = context_menu_items(element, menu.id())?;
        menu.set_items(items)
            .map_err(|e| build_error(element, e.to_string()))?;
        if has_any_property(element, style, styles::supported_fields("ContextMenu")) {
            let mut target = *menu.style();
            styles::apply_context_menu_style(element, style, &mut target)?;
            target
                .validate()
                .map_err(|e| build_error(element, e.to_string()))?;
            menu.set_declarative_style(target);
        }
        menu.set_visible(bool_property(element, style, "open")?.unwrap_or(false));
        Ok(menu)
    }
}

/// 作者验证与运行构建共用数据解析，不创建Widget或加载图标资源。
pub(in crate::declarative::builder) fn validate_context_menu_properties(
    element: &UiElement,
) -> Result<(), DeclarativeError> {
    strict_segmented_bool(element.attribute("open"), element, "ContextMenu open")?;
    strict_segmented_bool(
        element.attribute("global-overlay"),
        element,
        "ContextMenu global-overlay",
    )?;
    context_menu_items(element, uuid::Uuid::nil()).map(|_| ())
}
fn context_menu_items(
    element: &UiElement,
    owner: uuid::Uuid,
) -> Result<Vec<ContextMenuItem>, DeclarativeError> {
    fn parse(
        children: &[UiElement],
        owner: uuid::Uuid,
        depth: usize,
        path: &str,
        count: &mut usize,
        bytes: &mut usize,
    ) -> Result<Vec<ContextMenuItem>, DeclarativeError> {
        if depth > ContextMenu::MAX_DEPTH {
            return Err(DeclarativeError::Build {
                tag: "ContextMenu".into(),
                message: "menu depth exceeds budget".into(),
            });
        }
        let mut result = Vec::new();
        for (index, element) in children.iter().enumerate() {
            *count = count.saturating_add(1);
            if *count > ContextMenu::MAX_ITEMS {
                return Err(build_error(element, "menu item count exceeds budget"));
            }
            if element.tag != "MenuItem" {
                return Err(build_error(
                    element,
                    "ContextMenu only accepts MenuItem data",
                ));
            }
            for name in element.attributes.keys() {
                if !matches!(
                    name.as_str(),
                    "key"
                        | "label"
                        | "disabled"
                        | "icon-ref"
                        | "kind"
                        | "checked"
                        | "group"
                        | "danger"
                        | "shortcut"
                ) {
                    return Err(build_error(
                        element,
                        format!("unsupported MenuItem property {name}"),
                    ));
                }
            }
            reject_item_binding(element)?;
            let label = element
                .attribute("label")
                .filter(|s| !s.is_empty())
                .unwrap_or(element.text.as_str());
            let key = element.attribute("key");
            if key.is_some_and(|s| s.trim().is_empty() || s.len() > 4096) || label.len() > 4096 {
                return Err(build_error(element, "invalid menu text/key budget"));
            }
            *bytes = bytes
                .saturating_add(label.len())
                .saturating_add(key.map_or(0, str::len));
            if *bytes > ContextMenu::MAX_TEXT_BYTES {
                return Err(build_error(element, "menu text exceeds budget"));
            }
            let item_path = format!("{path}/{index}");
            let identity = key.map_or_else(|| format!("path:{item_path}"), |s| format!("key:{s}"));
            let mut item = ContextMenuItem::new(label);
            item.id = uuid::Uuid::new_v5(&owner, identity.as_bytes());
            item.key = key.map(str::to_owned);
            let checked =
                strict_segmented_bool(element.attribute("checked"), element, "MenuItem checked")?;
            let group = element.attribute("group");
            item.kind = match element.attribute("kind").unwrap_or("command") {
                "command" => crate::MenuItemKind::Command,
                "separator" => crate::MenuItemKind::Separator,
                "group" => crate::MenuItemKind::GroupHeading,
                "checkbox" => crate::MenuItemKind::Checkbox { checked },
                "radio" => crate::MenuItemKind::Radio {
                    group: group
                        .ok_or_else(|| build_error(element, "radio item requires group"))?
                        .to_owned(),
                    checked,
                },
                _ => return Err(build_error(element, "unknown MenuItem kind")),
            };
            if element.attribute("checked").is_some()
                && !matches!(
                    item.kind,
                    crate::MenuItemKind::Checkbox { .. } | crate::MenuItemKind::Radio { .. }
                )
            {
                return Err(build_error(element, "checked requires checkbox/radio kind"));
            }
            if group.is_some() && !matches!(item.kind, crate::MenuItemKind::Radio { .. }) {
                return Err(build_error(element, "group requires radio kind"));
            }
            item.danger =
                strict_segmented_bool(element.attribute("danger"), element, "MenuItem danger")?;
            item.shortcut = element.attribute("shortcut").map(str::to_owned);

            item.enabled = !strict_segmented_bool(
                element.attribute("disabled"),
                element,
                "MenuItem disabled",
            )?;
            item.icon = match element.attribute("icon-ref") {
                None | Some("" | "none") => None,
                Some(value) => parse_icon_reference(value, element, "icon-ref")?,
            };
            if !element.children.is_empty() {
                item.children = parse(
                    &element.children,
                    owner,
                    depth + 1,
                    &item_path,
                    count,
                    bytes,
                )?;
            }
            result.push(item);
        }
        Ok(result)
    }
    let mut count = 0;
    let mut bytes = 0;
    let items = parse(&element.children, owner, 1, "", &mut count, &mut bytes)?;
    ContextMenu::validate_item_tree(&items).map_err(|e| build_error(element, e.to_string()))?;
    Ok(items)
}
