use super::super::*;

impl Builder<'_> {
    /// 从源文字和样式构建标签，保留文本字面语义。
    pub(in crate::declarative::builder) fn build_label(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Label, DeclarativeError> {
        let visual_override = has_any_property(
            element,
            style,
            &[
                "color",
                "background",
                "border-color",
                "border-width",
                "padding",
                "font-size",
                "font-family",
                "font-weight",
                "text-align",
                "min-width",
                "min-height",
            ],
        );
        let mut target = LabelStyle::default();
        styles::apply_label_style(element, style, &mut target)?;
        let mut label = if visual_override {
            Label::with_style(element_text(element), target)
        } else {
            Label::new(element_text(element))
        };
        if let Some(format) = element.attribute("format") {
            label
                .try_set_format(format)
                .map_err(|message| build_error(element, message))?;
        }
        Ok(label)
    }

    /// 构建基础文字节点并应用已解析的外观字段。
    pub(in crate::declarative::builder) fn build_text(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Text, DeclarativeError> {
        let mut text = Text::themed(element_text(element));
        if has_any_property(
            element,
            style,
            &["color", "font-size", "font-family", "line-height"],
        ) {
            styles::apply_text_style(element, style, text.style_mut())?;
        }
        Ok(text)
    }

    /// 校验有限公式源码与样式后创建只读公式控件；静态非法源码拒绝构建。
    #[cfg(feature = "math-formula")]
    pub(in crate::declarative::builder) fn build_math_formula(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<crate::MathFormula, DeclarativeError> {
        let source = element.attribute("text").unwrap_or(&element.text);
        crate::formula::validate_formula_source(source, crate::formula::FormulaLimits::default())
            .map_err(|error| build_error(element, format!("invalid formula: {error}")))?;
        let mut formula = crate::MathFormula::new(source);
        formula.set_math_style(match element.attribute("math-style").unwrap_or("display") {
            "display" => crate::MathStyle::Display,
            "text" => crate::MathStyle::Text,
            value => {
                return Err(build_error(
                    element,
                    format!("math-style must be display or text, got '{value}'"),
                ));
            }
        });
        if let Some(label) = element.attribute("semantics-label") {
            if label.len() > crate::MATH_FORMULA_MAX_SEMANTICS_LABEL_BYTES {
                return Err(build_error(
                    element,
                    format!(
                        "semantics-label exceeds {} bytes",
                        crate::MATH_FORMULA_MAX_SEMANTICS_LABEL_BYTES
                    ),
                ));
            }
            formula
                .set_semantics_label(Some(label.to_owned()))
                .map_err(|error| {
                    build_error(element, format!("invalid semantics-label: {error}"))
                })?;
        }
        if has_any_property(
            element,
            style,
            &["color", "font-size", "font-family", "formula-align"],
        ) {
            let mut target = formula.style().clone();
            styles::apply_math_formula_style(element, style, &mut target)?;
            formula.set_declarative_style(target);
        }
        Ok(formula)
    }

    /// 解析语义排版、复制、编辑和省略配置；不把动作配置转换成业务回调对象。
    pub(in crate::declarative::builder) fn build_typography(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Typography, DeclarativeError> {
        let variant = match property(element, style, "variant").unwrap_or("text") {
            "text" => TypographyVariant::Text,
            "paragraph" => TypographyVariant::Paragraph,
            "title" => {
                TypographyVariant::title(u64_property(element, style, "level")?.unwrap_or(1) as u8)
            }
            value => {
                return Err(build_error(
                    element,
                    format!("Typography variant must be text, paragraph, or title, got '{value}'"),
                ));
            }
        };
        let mut typography = Typography::new(element_text(element), variant);
        typography.set_tone(match property(element, style, "type").unwrap_or("default") {
            "default" => TypographyTone::Default,
            "secondary" => TypographyTone::Secondary,
            "success" => TypographyTone::Success,
            "warning" => TypographyTone::Warning,
            "danger" => TypographyTone::Danger,
            value => {
                return Err(build_error(
                    element,
                    format!(
                        "Typography type must be default, secondary, success, warning, or danger, got '{value}'"
                    ),
                ));
            }
        });
        typography.set_disabled(bool_property(element, style, "disabled")?.unwrap_or(false));
        typography.set_decorations(TypographyDecorations {
            mark: bool_property(element, style, "mark")?.unwrap_or(false),
            code: bool_property(element, style, "code")?.unwrap_or(false),
            keyboard: bool_property(element, style, "keyboard")?.unwrap_or(false),
            underline: bool_property(element, style, "underline")?.unwrap_or(false),
            delete: bool_property(element, style, "delete")?.unwrap_or(false),
            strong: bool_property(element, style, "strong")?.unwrap_or(false),
            italic: bool_property(element, style, "italic")?.unwrap_or(false),
        });
        if bool_property(element, style, "copyable")?.unwrap_or(false) {
            typography.set_copyable(Some(TypographyCopyable {
                text: property(element, style, "copy-text").map(str::to_owned),
            }));
        }
        if bool_property(element, style, "editable")?.unwrap_or(false) {
            typography.set_editable(Some(TypographyEditable {
                max_length: u64_property(element, style, "edit-max-length")?
                    .map(|value| value as usize),
            }));
            typography.set_editing(bool_property(element, style, "editing")?.unwrap_or(false));
        }
        if bool_property(element, style, "ellipsis")?.unwrap_or(false)
            || property(element, style, "ellipsis-rows").is_some()
        {
            typography.set_ellipsis(Some(TypographyEllipsis {
                rows: u64_property(element, style, "ellipsis-rows")?.unwrap_or(1) as u16,
                expandable: bool_property(element, style, "expandable")?.unwrap_or(false),
                collapsible: bool_property(element, style, "collapsible")?.unwrap_or(false),
                suffix: property(element, style, "suffix")
                    .unwrap_or_default()
                    .to_owned(),
                expand_symbol: property(element, style, "expand-symbol")
                    .unwrap_or("展开")
                    .to_owned(),
                collapse_symbol: property(element, style, "collapse-symbol")
                    .unwrap_or("收起")
                    .to_owned(),
            }));
            typography.set_expanded(bool_property(element, style, "expanded")?.unwrap_or(false));
        }

        if has_any_property(
            element,
            style,
            &[
                "color",
                "font-size",
                "line-height",
                "font-family",
                "margin-top",
                "margin-bottom",
                "padding",
                "mark-background",
                "code-background",
                "code-border-color",
                "corner-radius",
            ],
        ) {
            styles::apply_typography_style(element, style, typography.style_mut())?;
        }
        Ok(typography)
    }

    /// 解析注册引用或兼容符号／SVG 入口，校验互斥来源和尺寸，不隐式加载图标包。
    pub(in crate::declarative::builder) fn build_icon(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Icon, DeclarativeError> {
        let svg_path = property(element, style, "svg-path");
        let reference = property(element, style, "icon-ref");
        let glyph = property(element, style, "symbol").is_some()
            || element.attribute("text").is_some()
            || !element.text.trim().is_empty();
        if usize::from(svg_path.is_some()) + usize::from(reference.is_some()) + usize::from(glyph)
            > 1
        {
            return Err(build_error(
                element,
                "use only one Icon source: icon-ref, svg-path, or glyph text/symbol",
            ));
        }
        if reference.is_some()
            && has_any_property(element, style, &["view-box", "svg-mode", "stroke-width"])
        {
            return Err(build_error(
                element,
                "view-box, svg-mode, and stroke-width require the legacy svg-path source",
            ));
        }
        let mut icon = if let Some(value) = reference {
            match parse_icon_reference(value, element, "icon-ref")? {
                Some(reference) => Icon::from_ref(reference),
                None => Icon::empty_resource(),
            }
        } else if let Some(path) = svg_path {
            Icon::from_svg(parse_simple_svg_icon(
                element,
                path,
                property(element, style, "view-box").unwrap_or("0 0 24 24"),
                property(element, style, "svg-mode").unwrap_or("fill"),
                number(element, style, "stroke-width")?.unwrap_or(1.5),
            )?)
        } else if !glyph
            && element.attribute("bind").is_some()
            && element
                .attribute("bind-property")
                .is_none_or(|value| value == "icon-ref")
        {
            Icon::empty_resource()
        } else {
            Icon::new(
                property(element, style, "symbol")
                    .map(str::to_owned)
                    .unwrap_or_else(|| element_text(element)),
            )
        };
        if has_any_property(
            element,
            style,
            &[
                "size",
                "icon-size",
                "font-size",
                "color",
                "background",
                "border-color",
                "border-width",
                "corner-radius",
            ],
        ) {
            styles::apply_icon_style(element, style, icon.style_mut())?;
        }
        if svg_path.is_some() {
            let mut options = SvgIconOptions::default();
            match property(element, style, "svg-mode").unwrap_or("fill") {
                "fill" => options.fill = Some(icon.style().color),
                "stroke" => {
                    options.stroke_color = Some(icon.style().color);
                    options.stroke_width = Some(
                        number(element, style, "stroke-width")?
                            .unwrap_or(1.5)
                            .max(0.1),
                    );
                }
                value => {
                    return Err(build_error(
                        element,
                        format!("Icon 'svg-mode' must be fill or stroke, got '{value}'"),
                    ));
                }
            }
            icon.set_svg_options(options);
            icon.use_style_color_for_svg();
        }
        Ok(icon)
    }

    /// 按已注册图片来源构建绘制控件；未登记的资源名称返回错误。
    pub(in crate::declarative::builder) fn build_image(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Image, DeclarativeError> {
        let source = property(element, style, "source")
            .map(|name| {
                self.factories
                    .image_resource(name)
                    .map(|resource| ImageSource::new(resource.handle, resource.size))
                    .ok_or_else(|| build_error(element, format!("unknown image resource '{name}'")))
            })
            .transpose()?;
        let mut image = Image::new(source);
        if let Some(fit_raw) = property(element, style, "fit") {
            let fit = match fit_raw {
                "stretch" => crate::widgets::image::ImageFit::Stretch,
                "contain" => crate::widgets::image::ImageFit::Contain,
                "cover" => crate::widgets::image::ImageFit::Cover,
                "none" => crate::widgets::image::ImageFit::None,
                value => {
                    return Err(build_error(
                        element,
                        format!(
                            "Image fit must be stretch, contain, cover, or none, got '{value}'"
                        ),
                    ));
                }
            };
            image.style_mut().draw = crate::widgets::image::ImageDrawType::Simple(fit);
        }
        if has_any_property(
            element,
            style,
            &[
                "width",
                "height",
                "min-width",
                "min-height",
                "background",
                "color",
            ],
        ) {
            styles::apply_image_style(element, style, image.style_mut())?;
        }
        Ok(image)
    }

    /// 解析水平／垂直方向和外观后创建分隔线。
    pub(in crate::declarative::builder) fn build_divider(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Divider, DeclarativeError> {
        let orientation = match property(element, style, "orientation").unwrap_or("horizontal") {
            "horizontal" => DividerOrientation::Horizontal,
            "vertical" => DividerOrientation::Vertical,
            value => {
                return Err(build_error(
                    element,
                    format!("Divider orientation must be horizontal or vertical, got '{value}'"),
                ));
            }
        };
        let mut divider = Divider::new(orientation);
        if has_any_property(element, style, &["color", "width", "height"]) {
            styles::apply_divider_style(element, style, divider.style_mut())?;
        }
        Ok(divider)
    }

    /// 构建内联 `Alert` 提示横幅。
    pub(in crate::declarative::builder) fn build_alert(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<crate::Alert, DeclarativeError> {
        let kind = match property(element, style, "kind").unwrap_or("info") {
            "info" => crate::AlertKind::Info,
            "success" => crate::AlertKind::Success,
            "warning" => crate::AlertKind::Warning,
            "error" => crate::AlertKind::Error,
            other => {
                return Err(build_error(
                    element,
                    format!("Alert kind must be info, success, warning, or error, got '{other}'"),
                ));
            }
        };
        let title = property(element, style, "title")
            .or_else(|| (!element.text.trim().is_empty()).then_some(element.text.trim()))
            .unwrap_or("");
        let mut alert = crate::Alert::with_kind(kind, title);
        if let Some(desc) = property(element, style, "description") {
            alert.set_description(Some(desc.to_owned()));
        }
        if let Some(show_icon) = bool_property(element, style, "show-icon")? {
            alert.set_show_icon(show_icon);
        }
        if let Some(closable) = bool_property(element, style, "closable")? {
            alert.set_closable(closable);
        }
        if let Some(open) = bool_property(element, style, "open")? {
            alert.set_open(open);
        }
        Ok(alert)
    }

    /// 构建紧凑胶囊 `Tag` 标签。
    pub(in crate::declarative::builder) fn build_tag(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<crate::Tag, DeclarativeError> {
        let tone = match property(element, style, "tone").unwrap_or("neutral") {
            "neutral" => crate::TagTone::Neutral,
            "accent" => crate::TagTone::Accent,
            "success" => crate::TagTone::Success,
            "warning" => crate::TagTone::Warning,
            "danger" => crate::TagTone::Danger,
            other => {
                return Err(build_error(
                    element,
                    format!(
                        "Tag tone must be neutral, accent, success, warning, or danger, got '{other}'"
                    ),
                ));
            }
        };
        let text = property(element, style, "text")
            .or_else(|| (!element.text.trim().is_empty()).then_some(element.text.trim()))
            .unwrap_or("");
        let mut tag = crate::Tag::with_tone(tone, text);
        if let Some(bordered) = bool_property(element, style, "bordered")? {
            tag.set_bordered(bordered);
        }
        if let Some(closable) = bool_property(element, style, "closable")? {
            tag.set_closable(closable);
        }
        if let Some(clickable) = bool_property(element, style, "clickable")? {
            tag.set_clickable(clickable);
        }
        if let Some(selected) = bool_property(element, style, "selected")? {
            tag.set_selected(selected);
        }
        Ok(tag)
    }

    /// 构建 `Empty` 空状态占位控件（支持可选单个操作子控件）。
    pub(in crate::declarative::builder) fn build_empty(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<crate::Empty, DeclarativeError> {
        let title = property(element, style, "title")
            .or_else(|| (!element.text.trim().is_empty()).then_some(element.text.trim()))
            .unwrap_or("暂无内容");
        let mut empty = crate::Empty::new(title);
        if let Some(desc) = property(element, style, "description") {
            empty.set_description(Some(desc.to_owned()));
        }
        if element.children.len() > 1 {
            return Err(build_error(element, "Empty accepts at most one child widget"));
        }
        if let Some(child_el) = element.children.first() {
            let child = self.build_element(child_el)?;
            empty.set_child(Some(child));
        }
        Ok(empty)
    }

    /// 构建独立 `Spinner` 加载旋转指示器。
    pub(in crate::declarative::builder) fn build_spinner(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<crate::Spinner, DeclarativeError> {
        let size = match property(element, style, "size").unwrap_or("medium") {
            "small" => crate::SpinnerSize::Small,
            "medium" => crate::SpinnerSize::Medium,
            "large" => crate::SpinnerSize::Large,
            other => {
                return Err(build_error(
                    element,
                    format!("Spinner size must be small, medium, or large, got '{other}'"),
                ));
            }
        };
        let mut spinner = crate::Spinner::with_size(size);
        if let Some(label) = property(element, style, "label") {
            spinner.set_label(Some(label.to_owned()));
        }
        if let Some(spinning) = bool_property(element, style, "spinning")? {
            spinner.set_spinning(spinning);
        }
        Ok(spinner)
    }

    /// 构建 `Form` 表单容器及其 `FormItem` 字段包装项。
    pub(in crate::declarative::builder) fn build_form(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<crate::Form, DeclarativeError> {
        let layout_mode = match property(element, style, "layout").unwrap_or("vertical") {
            "vertical" => crate::FormLayout::Vertical,
            "horizontal" => crate::FormLayout::Horizontal,
            other => {
                return Err(build_error(
                    element,
                    format!("Form layout must be vertical or horizontal, got '{other}'"),
                ));
            }
        };
        let mut form = crate::Form::with_layout(layout_mode);
        if let Some(width) = number(element, style, "label-width")? {
            form.set_label_width(width);
        }
        let mut seen_keys = std::collections::BTreeSet::new();
        for item_el in &element.children {
            if item_el.tag != "FormItem" {
                return Err(build_error(
                    item_el,
                    format!("Form only accepts <FormItem> children, got <{}>", item_el.tag),
                ));
            }
            let key = item_el
                .attribute("key")
                .map(str::trim)
                .filter(|k| !k.is_empty())
                .ok_or_else(|| build_error(item_el, "FormItem requires a non-empty 'key'"))?;
            if !seen_keys.insert(key.to_owned()) {
                return Err(build_error(item_el, format!("duplicate FormItem key '{key}'")));
            }
            let label = item_el.attribute("label").unwrap_or("");
            if item_el.children.len() != 1 {
                return Err(build_error(
                    item_el,
                    "FormItem requires exactly one child widget",
                ));
            }
            let child = self.build_element(&item_el.children[0])?;
            let mut item = crate::FormItem::new(key, label, child);
            if let Some(raw) = item_el.attribute("required") {
                item.required = matches!(raw.trim(), "true" | "1");
            }
            if let Some(help) = item_el.attribute("help") {
                item.help = Some(help.to_owned());
            }
            if let Some(error) = item_el.attribute("error") {
                item.error = Some(error.to_owned());
            }
            form.push_item(item);
        }
        Ok(form)
    }

    /// 构建 `RichText` 富文本/Markdown + 公式展示控件。
    pub(in crate::declarative::builder) fn build_rich_text(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<crate::RichText, DeclarativeError> {
        let source = property(element, style, "text")
            .or_else(|| (!element.text.trim().is_empty()).then_some(element.text.as_str()))
            .unwrap_or("");
        Ok(crate::RichText::new(source))
    }

    /// 解析初始数值、范围与样式；仅设置显示状态，不产生用户数值事件。
    pub(in crate::declarative::builder) fn build_progress_bar(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<ProgressBar, DeclarativeError> {
        let (min, max, value) = progress::range(element, style)?;
        let mut progress = ProgressBar::new(min, max);
        progress.set_value(value);
        let config = progress::parameters(element, style, crate::ProgressConfig::default())?;
        progress
            .set_config(config)
            .map_err(|error| build_error(element, error.to_string()))?;
        if has_any_property(element, style, progress::STYLE_FIELDS) {
            let mut candidate = *progress.style();
            styles::apply_progress_bar_style(element, style, &mut candidate)?;
            progress.set_declarative_style(candidate);
        }
        progress.set_declarative_font_explicit(property(element, style, "font-size").is_some());
        Ok(progress)
    }

    /// 创建计数、圆点或状态徽标；按模式校验可选内容数量，不复制内容 Widget。
    /// 创建包裹恰一个子控件的纯文字提示，严格校验延时和枚举。
    pub(in crate::declarative::builder) fn build_tooltip(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Tooltip, DeclarativeError> {
        if element.children.len() != 1 {
            return Err(build_error(element, "Tooltip requires exactly one child"));
        }
        let title = property(element, style, "title")
            .or_else(|| property(element, style, "content"))
            .unwrap_or("");
        if title.len() > Tooltip::MAX_TITLE_BYTES {
            return Err(build_error(element, "Tooltip title exceeds 4096 bytes"));
        }
        let mut tooltip = Tooltip::new(self.build_element(&element.children[0])?, title);
        tooltip.set_enabled(!bool_property(element, style, "disabled")?.unwrap_or(false));
        if let Some(value) = property(element, style, "placement") {
            tooltip.set_placement(
                parse_tooltip_placement(value)
                    .ok_or_else(|| build_error(element, "invalid Tooltip placement"))?,
            );
        }
        if let Some(value) = property(element, style, "trigger") {
            let mut trigger = crate::TooltipTrigger::MANUAL;
            if value != "manual" {
                if value.trim().is_empty() {
                    return Err(build_error(element, "Tooltip trigger cannot be empty"));
                }
                for name in value
                    .split(|c: char| c.is_whitespace() || c == ',')
                    .filter(|s| !s.is_empty())
                {
                    match name {
                        "hover" => trigger.hover = true,
                        "focus" => trigger.focus = true,
                        "click" => trigger.click = true,
                        _ => {
                            return Err(build_error(
                                element,
                                "Tooltip trigger must contain hover, focus or click, or be manual",
                            ));
                        }
                    }
                }
            }
            tooltip.set_trigger(trigger);
        }
        let enter = number(element, style, "enter-delay")?.unwrap_or(0.1);
        let leave = number(element, style, "leave-delay")?.unwrap_or(0.1);
        if !tooltip.set_delays(enter, leave) {
            return Err(build_error(
                element,
                "Tooltip delays must be finite seconds in 0..60",
            ));
        }
        tooltip.set_arrow(bool_property(element, style, "arrow")?.unwrap_or(true));
        tooltip.set_point_at_center(
            bool_property(element, style, "arrow-point-at-center")?.unwrap_or(false),
        );
        tooltip.set_auto_adjust_overflow(
            bool_property(element, style, "auto-adjust-overflow")?.unwrap_or(true),
        );
        tooltip.set_open(bool_property(element, style, "open")?.unwrap_or(false));
        if has_any_property(element, style, styles::supported_fields("Tooltip")) {
            let mut visual = *tooltip.style();
            styles::apply_tooltip_style(element, style, &mut visual)?;
            tooltip.set_declarative_style(visual);
        }
        Ok(tooltip)
    }

    pub(in crate::declarative::builder) fn build_badge(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Badge, DeclarativeError> {
        let status = property(element, style, "status")
            .map(|value| parse_badge_status(value, element))
            .transpose()?;
        let dot = bool_property(element, style, "dot")?.unwrap_or(false);
        let count = u64_property(element, style, "count")?;
        if status.is_some() && (dot || count.is_some()) {
            return Err(build_error(
                element,
                "status cannot be combined with count or dot",
            ));
        }

        let text = element_text(element);
        let mut badge = if let Some(status) = status {
            Badge::status(status, text)
        } else if dot {
            Badge::dot()
        } else if count.is_none() && !text.trim().is_empty() {
            Badge::status(BadgeStatus::Default, text)
        } else {
            Badge::new(count.unwrap_or(0))
        };

        if matches!(badge.indicator(), crate::widgets::BadgeIndicator::Status(_))
            && !element.children.is_empty()
        {
            return Err(build_error(
                element,
                "status Badge cannot contain a child widget",
            ));
        }
        if element.children.len() > 1 {
            return Err(build_error(
                element,
                format!(
                    "Badge accepts at most one child, got {}",
                    element.children.len()
                ),
            ));
        }
        if let Some(child) = element.children.first() {
            badge.set_content(self.build_element(child)?);
        }

        badge.set_show_zero(bool_property(element, style, "show-zero")?.unwrap_or(false));
        if let Some(value) = u64_property(element, style, "overflow-count")? {
            badge.set_overflow_count(value);
        }
        if let Some(value) = property(element, style, "size") {
            badge.set_size(parse_badge_size(value, element)?);
        }
        if let Some(value) = optional_vector(element, style, "offset")? {
            badge.set_offset(value);
        }
        if let Some(value) = color(element, style, "color")? {
            badge.set_color(value);
        } else if let Some(value) = color(element, style, "background")? {
            badge.set_color(value);
        }

        let visual_properties = [
            "text-color",
            "border-color",
            "border-width",
            "success-color",
            "processing-color",
            "default-color",
            "error-color",
            "warning-color",
            "status-text-color",
            "indicator-height",
            "small-indicator-height",
            "horizontal-padding",
            "dot-size",
            "status-size",
            "status-text-gap",
            "font-size",
            "small-font-size",
            "status-font-size",
            "processing-ring-width",
        ];
        if has_any_property(element, style, &visual_properties) {
            styles::apply_badge_style(element, style, badge.style_mut())?;
        }

        Ok(badge)
    }

    /// 构建缎带位置和样式并包裹唯一内容，保持内容身份。
    pub(in crate::declarative::builder) fn build_badge_ribbon(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<BadgeRibbon, DeclarativeError> {
        let content = self.build_element(only_child(element)?)?;
        let mut ribbon = BadgeRibbon::new(element_text(element), content);
        if let Some(value) = property(element, style, "placement") {
            ribbon.set_placement(parse_badge_ribbon_placement(value, element)?);
        }
        if let Some(value) = color(element, style, "color")? {
            ribbon.set_color(value);
        } else if let Some(value) = color(element, style, "background")? {
            ribbon.set_color(value);
        }

        let visual_properties = [
            "text-color",
            "height",
            "min-width",
            "horizontal-padding",
            "font-size",
            "inset",
            "overhang",
            "fold-size",
            "fold-darkening",
            "corner-radius",
        ];
        if has_any_property(element, style, &visual_properties) {
            styles::apply_badge_ribbon_style(element, style, ribbon.style_mut())?;
        }
        Ok(ribbon)
    }

    /// 把递归 TreeNode 源数据转换为树模型，再装入 TreeView；数据节点不是独立工厂。
    pub(in crate::declarative::builder) fn build_tree_view(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<TreeView, DeclarativeError> {
        let visual_override = has_any_property(
            element,
            style,
            &[
                "background",
                "border-color",
                "border-width",
                "corner-radius",
                "compact",
                "padding",
                "row-height",
                "row-spacing",
                "font-size",
                "indent",
                "indent-guide-color",
                "indent-guide-width",
                "toggle-size",
                "toggle-color",
                "toggle-stroke-width",
                "color",
                "hover-background",
                "selected-background",
                "pressed-background",
            ],
        );
        let mut target = TreeViewStyle::default();
        styles::apply_tree_view_style(element, style, &mut target)?;
        let mut tree = if visual_override {
            TreeView::with_style(target)
        } else {
            TreeView::new()
        };
        for child in &element.children {
            tree.add_root(build_tree_node(child)?);
        }
        Ok(tree)
    }

    /// 解析 ListItem 数据并检查 key 唯一与初始 selected 存在，失败不交付部分列表。
    pub(in crate::declarative::builder) fn build_list_view(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<ListView, DeclarativeError> {
        let visual_override = has_any_property(
            element,
            style,
            &[
                "background",
                "border-color",
                "border-width",
                "corner-radius",
                "padding",
                "row-height",
                "row-spacing",
                "font-size",
                "secondary-font-size",
                "color",
                "secondary-color",
                "hover-background",
                "selected-background",
                "pressed-background",
                "selection-indicator-color",
            ],
        );
        let mut target = ListViewStyle::default();
        styles::apply_list_view_style(element, style, &mut target)?;
        let selected_key = element.attribute("selected");
        let mut selected_id = None;
        let mut keys = HashSet::new();
        let mut list = if visual_override {
            ListView::with_style(target)
        } else {
            ListView::new()
        };
        for child in &element.children {
            let item = build_list_item(child)?;
            if !keys.insert(item.key.clone()) {
                return Err(build_error(
                    child,
                    format!("duplicate ListItem key '{}'", item.key),
                ));
            }
            if selected_key == Some(item.key.as_str()) {
                selected_id = Some(item.id);
            }
            list.add_item(item);
        }
        if let Some(selected_key) = selected_key
            && selected_id.is_none()
        {
            return Err(build_error(
                element,
                format!("selected ListItem key '{selected_key}' does not exist"),
            ));
        }
        list.set_selected(selected_id);
        list.set_enabled(!bool_property(element, style, "disabled")?.unwrap_or(false));
        Ok(list)
    }

    /// 解析分类、属性、过滤与锁定配置，检查分类和属性 key；领域写入仍由应用负责。
    #[cfg(feature = "inspector")]
    pub(in crate::declarative::builder) fn build_inspector(
        &self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Inspector, DeclarativeError> {
        let visual_properties = [
            "min-size",
            "padding",
            "header-height",
            "category-height",
            "row-height",
            "row-spacing",
            "label-width",
            "description-height",
            "action-button-size",
            "background",
            "header-background",
            "category-background",
            "row-background",
            "border-color",
            "title-color",
            "label-color",
            "value-color",
            "muted-color",
            "accent-color",
        ];
        let mut target = InspectorStyle::default();
        styles::apply_inspector_style(element, style, &mut target)?;
        let mut inspector = if has_any_property(element, style, &visual_properties) {
            Inspector::with_style(element.attribute("title").unwrap_or("Inspector"), target)
        } else {
            Inspector::new(element.attribute("title").unwrap_or("Inspector"))
        };
        if let Some(subtitle) = element.attribute("subtitle") {
            inspector.set_subtitle(subtitle);
        }
        if let Some(message) = element.attribute("empty-message") {
            inspector.set_empty_message(message);
        }
        if let Some(search) = element.attribute("search") {
            inspector.set_search_query(search);
        }
        if let Some(filter) = element.attribute("filter") {
            inspector.set_filter(match filter {
                "all" => crate::widgets::InspectorFilter::All,
                "modified" => crate::widgets::InspectorFilter::Modified,
                "favorites" => crate::widgets::InspectorFilter::Favorites,
                value => {
                    return Err(build_error(
                        element,
                        format!(
                            "Inspector filter must be all, modified or favorites, got '{value}'"
                        ),
                    ));
                }
            });
        }
        if let Some(show) = bool_attribute(element, "show-advanced")? {
            inspector.set_show_advanced(show);
        }
        let locked = bool_attribute(element, "locked")?;
        let mut category_keys = HashSet::new();
        let mut property_keys = HashSet::new();
        let mut categories = Vec::new();
        for child in &element.children {
            if child.tag != "InspectorCategory" && child.tag != "Category" {
                return Err(build_error(
                    child,
                    "Inspector only accepts InspectorCategory children",
                ));
            }
            let category = build_inspector_category(child, &mut property_keys)?;
            if !category_keys.insert(category.key.clone()) {
                return Err(build_error(
                    child,
                    format!("duplicate Inspector category key '{}'", category.key),
                ));
            }
            categories.push(category);
        }
        if !categories.is_empty() {
            inspector.set_categories(categories);
        }
        if let Some(locked) = locked {
            inspector.set_locked(locked);
        }
        Ok(inspector)
    }
}

/// 将声明式十二方位解析到共享浮层定位枚举。
fn parse_tooltip_placement(value: &str) -> Option<crate::TooltipPlacement> {
    use crate::TooltipPlacement::*;
    Some(match value {
        "top" => Top,
        "topLeft" | "top-left" => TopLeft,
        "topRight" | "top-right" => TopRight,
        "bottom" => Bottom,
        "bottomLeft" | "bottom-left" => BottomLeft,
        "bottomRight" | "bottom-right" => BottomRight,
        "left" => Left,
        "leftTop" | "left-top" => LeftTop,
        "leftBottom" | "left-bottom" => LeftBottom,
        "right" => Right,
        "rightTop" | "right-top" => RightTop,
        "rightBottom" | "right-bottom" => RightBottom,
        _ => return None,
    })
}

#[cfg(feature = "descriptions")]
pub(in crate::declarative::builder) struct DescriptionsParameters {
    title: String,
    column: usize,
    responsive: Vec<(f32, usize)>,
    layout: DescriptionLayout,
    size: DescriptionSize,
    bordered: bool,
    colon: bool,
    enabled: bool,
}
/// 运行构建与纯作者验证共用结构及参数检查；不创建控件或字体。
#[cfg(feature = "descriptions")]
pub(in crate::declarative::builder) fn descriptions_parameters(
    element: &UiElement,
    style: &ResolvedStyle,
) -> Result<DescriptionsParameters, DeclarativeError> {
    let err = |message: &str| build_error(element, message);
    let title = property(element, style, "title").unwrap_or("").to_owned();
    let column = property(element, style, "column")
        .unwrap_or("3")
        .parse::<usize>()
        .map_err(|_| err("Descriptions column must be an integer in 1..64"))?;
    if column == 0 || column > Descriptions::MAX_COLUMNS {
        return Err(err("Descriptions column must be in 1..64"));
    }
    let mut responsive = vec![];
    if let Some(raw) = property(element, style, "responsive-columns") {
        if raw.is_empty() {
            return Err(err("Descriptions responsive-columns cannot be empty"));
        }
        for part in raw.split(',') {
            let Some((width, count)) = part.trim().split_once(':') else {
                return Err(err(
                    "Descriptions responsive-columns must use width:column pairs",
                ));
            };
            let w = width
                .trim()
                .parse::<f32>()
                .map_err(|_| err("invalid responsive width"))?;
            let c = count
                .trim()
                .parse::<usize>()
                .map_err(|_| err("invalid responsive column"))?;
            if !w.is_finite()
                || w < 0.
                || c == 0
                || c > Descriptions::MAX_COLUMNS
                || responsive.last().is_some_and(|(old, _)| w <= *old)
            {
                return Err(err(
                    "Descriptions responsive columns must have finite increasing widths and valid counts",
                ));
            }
            responsive.push((w, c));
            if responsive.len() > 16 {
                return Err(err(
                    "Descriptions supports at most 16 responsive breakpoints",
                ));
            }
        }
        if responsive[0].0 != 0. {
            return Err(err("Descriptions responsive columns must start at 0"));
        }
    }
    let layout = match property(element, style, "layout").unwrap_or("horizontal") {
        "horizontal" => DescriptionLayout::Horizontal,
        "vertical" => DescriptionLayout::Vertical,
        _ => return Err(err("Descriptions layout must be horizontal or vertical")),
    };
    let size = match property(element, style, "size").unwrap_or("large") {
        "large" => DescriptionSize::Large,
        "medium" => DescriptionSize::Medium,
        "small" => DescriptionSize::Small,
        _ => return Err(err("Descriptions size must be large, medium or small")),
    };
    if title.len() > Descriptions::MAX_LABEL_BYTES {
        return Err(err("Descriptions title budget exceeded"));
    }
    let mut count = 0;
    let mut extra = false;
    let mut keys = HashSet::new();
    let mut bytes = title.len();
    for item in &element.children {
        if item.tag == "Extra" {
            if extra
                || item.children.len() != 1
                || !item.attributes.is_empty()
                || !item.text.trim().is_empty()
            {
                return Err(build_error(
                    item,
                    "Descriptions accepts one Extra with exactly one Widget",
                ));
            }
            extra = true;
            continue;
        }
        if item.tag != "DescriptionItem" {
            return Err(build_error(
                item,
                "Descriptions children must be DescriptionItem or Extra",
            ));
        }
        count += 1;
        if count > Descriptions::MAX_ITEMS {
            return Err(build_error(item, "Descriptions item budget exceeded"));
        }
        for field in item.attributes.keys() {
            if !matches!(field.as_str(), "key" | "label" | "text" | "bind" | "format" | "span") {
                return Err(build_error(
                    item,
                    format!("unsupported DescriptionItem attribute '{field}'"),
                ));
            }
        }
        let key = item
            .attribute("key")
            .ok_or_else(|| build_error(item, "DescriptionItem requires key"))?;
        let label = item.attribute("label").unwrap_or("");
        if key.is_empty() || !keys.insert(key) {
            return Err(build_error(
                item,
                "DescriptionItem key must be nonempty and unique",
            ));
        }
        if key.len() > Descriptions::MAX_LABEL_BYTES || label.len() > Descriptions::MAX_LABEL_BYTES
        {
            return Err(build_error(
                item,
                "DescriptionItem label/key budget exceeded",
            ));
        }
        let text = item.attribute("text");
        let bind = item.attribute("bind");
        if bind.is_some_and(|path| path.trim().is_empty()) {
            return Err(build_error(item, "DescriptionItem bind path must be nonempty"));
        }
        let sources = usize::from(text.is_some())
            + usize::from(bind.is_some())
            + usize::from(!item.children.is_empty());
        if !item.text.trim().is_empty() || sources != 1 || (!item.children.is_empty() && item.children.len() != 1) {
            return Err(build_error(
                item,
                "DescriptionItem requires exactly one of text, bind, or a single Widget child",
            ));
        }
        bytes = bytes.saturating_add(key.len() + label.len() + text.map_or(0, str::len));
        if bytes > Descriptions::MAX_TEXT_BYTES {
            return Err(build_error(item, "Descriptions text budget exceeded"));
        }
        description_span(item)?;
    }
    Ok(DescriptionsParameters {
        title,
        column,
        responsive,
        layout,
        size,
        bordered: bool_property(element, style, "bordered")?.unwrap_or(false),
        colon: bool_property(element, style, "colon")?.unwrap_or(true),
        enabled: !bool_property(element, style, "disabled")?.unwrap_or(false),
    })
}
#[cfg(feature = "descriptions")]
fn description_span(item: &UiElement) -> Result<DescriptionSpan, DeclarativeError> {
    match item.attribute("span").unwrap_or("1") {
        "filled" => Ok(DescriptionSpan::Filled),
        raw => {
            let n = raw.parse::<usize>().map_err(|_| {
                build_error(item, "DescriptionItem span must be an integer or filled")
            })?;
            if n == 0 || n > Descriptions::MAX_COLUMNS {
                return Err(build_error(item, "DescriptionItem span must be in 1..64"));
            }
            Ok(DescriptionSpan::Columns(n))
        }
    }
}

#[cfg(feature = "descriptions")]
impl Builder<'_> {
    /// 构建真实保留的详情内容树；全部配置验证成功才挂载条目。
    pub(in crate::declarative::builder) fn build_descriptions(
        &mut self,
        element: &UiElement,
        style: &ResolvedStyle,
    ) -> Result<Descriptions, DeclarativeError> {
        let p = descriptions_parameters(element, style)?;
        let mut control = Descriptions::new();
        control
            .set_title(p.title)
            .map_err(|e| build_error(element, e.to_string()))?;
        control
            .set_column(p.column)
            .map_err(|e| build_error(element, e.to_string()))?;
        control
            .set_responsive_columns(p.responsive)
            .map_err(|e| build_error(element, e.to_string()))?;
        control.set_layout(p.layout);
        control.set_size(p.size);
        control.set_bordered(p.bordered);
        control.set_colon(p.colon);
        control.set_enabled(p.enabled);
        let mut items = vec![];
        for item in &element.children {
            if item.tag == "Extra" {
                control
                    .set_extra(Some(self.build_element(&item.children[0])?))
                    .map_err(|e| build_error(item, e.to_string()))?;
                continue;
            }
            let key = item
                .attribute("key")
                .ok_or_else(|| build_error(item, "DescriptionItem requires key"))?;
            let label = item.attribute("label").unwrap_or("");
            let mut value = if let Some(text) = item.attribute("text") {
                DescriptionItem::text(key, label, text)
            } else if let Some(bind_path) = item.attribute("bind") {
                let mut bound_label = Label::new("");
                if let Some(format) = item.attribute("format") {
                    bound_label
                        .try_set_format(format)
                        .map_err(|message| build_error(item, message))?;
                }
                let widget_id = bound_label.id();
                self.bindings.push(UiBinding {
                    widget: widget_id,
                    path: bind_path.to_owned(),
                    property: BindingProperty::Text,
                });
                self.binding_adapters.insert(widget_id, label_binding());
                DescriptionItem::new(key, label, Box::new(bound_label))
            } else {
                DescriptionItem::new(key, label, self.build_element(&item.children[0])?)
            };
            value
                .set_span(description_span(item)?)
                .map_err(|e| build_error(item, e.to_string()))?;
            items.push(value);
        }
        control
            .set_items(items)
            .map_err(|e| build_error(element, e.to_string()))?;
        if has_any_property(element, style, styles::supported_fields("Descriptions")) {
            let mut target = *control.style();
            styles::apply_descriptions_style(element, style, &mut target)?;
            control.set_declarative_style(target);
        }
        Ok(control)
    }
}
