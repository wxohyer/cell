//! 纯校验已实现的父 Slot 与声明式子节点拓扑。
//! 此处不完整校验控件内容、绑定、资源、keyed 数据行或任意自定义工厂参数，
//! 也不创建控件、访问字体、窗口或 GPU。

use super::{
    DeclarativeError, LayoutChildTopology, LayoutParticipation, ResolvedStyle, SlotParentKind,
    StyleSheet, StyleSource, Theme, UiDocument, UiElement, WidgetChildPolicy,
    WidgetFactoryRegistry, WidgetLayoutCapability, WidgetLayoutDescriptor, build_error,
    layout_slots, number, property, validate_child_count,
};
use crate::layout::{
    Align, AnchorAxis, AnchorSlot, CanvasSlot, LayoutLength, LinearSlot, OverlaySlot,
};
use std::collections::{BTreeMap, HashSet};

const MAX_NODES: usize = 10_000;
const MAX_DEPTH: usize = 128;
const MAX_DIAGNOSTICS: usize = 128;

/// 归一化后的父容器 Slot；旧固有尺寸子节点不持有 Slot。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ValidatedSlot {
    Anchor(AnchorSlot),
    Overlay(OverlaySlot),
    Linear(LinearSlot),
    Item(crate::ItemLayout),
    Canvas(CanvasSlot),
}

/// 纯布局校验得到的节点记录，保留父 Slot 与作者来源，不持有运行控件。
#[derive(Clone, Debug, PartialEq)]
pub struct ValidatedLayoutNode {
    /// 相对文档根的路径，子节点索引从 1 开始。
    pub element_path: String,
    pub tag: String,
    pub source_key: Option<super::super::SourceElementKey>,
    pub slot: Option<ValidatedSlot>,
    /// 按 CSS、行内样式和 XML 优先级得到的 Slot 作者来源。
    pub sources: BTreeMap<String, StyleSource>,
}

/// 携带元素路径和字段名的布局校验错误，供作者工具定位。
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LayoutDiagnostic {
    pub element_path: String,
    pub field: String,
    pub message: String,
}

impl std::fmt::Display for LayoutDiagnostic {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{} [{}]: {}",
            self.element_path, self.field, self.message
        )
    }
}

/// 成功仅表示父 Slot、已支持布局字段及子节点数量合法，不代表整份控件作品已获准保存。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayoutValidationReport {
    pub nodes: Vec<ValidatedLayoutNode>,
    pub diagnostics: Vec<LayoutDiagnostic>,
    /// 节点、深度或诊断预算阻止完整遍历时为 true。
    pub truncated: bool,
}

impl LayoutValidationReport {
    /// 仅当遍历未截断且没有布局诊断时为真；不代表绑定、资源或完整作品正文已通过校验。
    pub fn is_valid(&self) -> bool {
        !self.truncated && self.diagnostics.is_empty()
    }
}

/// 不调用工厂，按已登记合同校验父 Slot 和精确排列能力。
/// 自定义属性仍由所属控件的作者校验器负责。
pub fn validate_layout_document(
    document: &UiDocument,
    styles: &StyleSheet,
    registry: &WidgetFactoryRegistry,
    theme: &Theme,
) -> LayoutValidationReport {
    let mut validator = Validator {
        styles,
        registry,
        theme,
        report: LayoutValidationReport::default(),
        visited: 0,
        ids: HashSet::new(),
    };
    validator.widget(&document.root, None, element_path("", &document.root, 0), 0);
    validator.report
}

/// 有预算的布局遍历器，读取注册合同而不调用 Widget 工厂。
struct Validator<'a> {
    styles: &'a StyleSheet,
    registry: &'a WidgetFactoryRegistry,
    theme: &'a Theme,
    report: LayoutValidationReport,
    visited: usize,
    ids: HashSet<String>,
}

impl Validator<'_> {
    /// 追加带路径与字段的诊断；到达诊断预算即标记 truncated，后续遍历停止。
    fn error(&mut self, path: &str, field: impl Into<String>, message: impl Into<String>) {
        if self.report.diagnostics.len() >= MAX_DIAGNOSTICS {
            self.report.truncated = true;
            return;
        }
        self.report.diagnostics.push(LayoutDiagnostic {
            element_path: path.to_owned(),
            field: field.into(),
            message: message.into(),
        });
    }

    /// 在读取节点前统一计入节点与深度预算；预算失败留下诊断并禁止继续深入。
    fn enter(&mut self, path: &str, depth: usize) -> bool {
        if self.report.truncated {
            return false;
        }
        if depth > MAX_DEPTH || self.visited >= MAX_NODES {
            self.error(
                path,
                "document",
                "layout validation node/depth budget exceeded",
            );
            self.report.truncated = true;
            return false;
        }
        self.visited += 1;
        true
    }

    /// 只查询注册合同校验 Widget 节点、入边与子拓扑；按活动语法区分实际子控件和数据包装。
    fn widget(
        &mut self,
        element: &UiElement,
        parent: Option<SlotParentKind>,
        path: String,
        depth: usize,
    ) {
        if !self.enter(&path, depth) {
            return;
        }
        let Some(descriptor) = self.registry.descriptor(&element.tag) else {
            self.error(
                &path,
                "tag",
                WidgetFactoryRegistry::unavailable_widget_error(&element.tag).to_string(),
            );
            return;
        };
        let layout = *self
            .registry
            .layout_descriptor(&element.tag)
            .expect("registered layout");
        if let Err(error) = validate_child_count(element, descriptor.child_policy) {
            self.error(&path, "children", error.to_string());
        }
        if let Some(id) = element.id()
            && !self.ids.insert(id.to_owned())
        {
            self.error(&path, "id", format!("duplicate widget id '{id}'"));
        }
        let mut grid_cell_size = None;
        match resolve_layout(element, self.styles, self.theme, Some(&descriptor)) {
            Ok((resolved, style, sources)) => {
                if layout.child_slot == SlotParentKind::Grid {
                    grid_cell_size =
                        layout_slots::nonnegative_vector(&resolved, &style, "cell-size")
                            .ok()
                            .flatten();
                }
                let slot = match validate_incoming_slot(&resolved, parent, layout) {
                    Ok(slot) => slot,
                    Err(error) => {
                        self.error(&path, error_field(&error), error.to_string());
                        None
                    }
                };
                if let Err(error) = validate_container_fields(&resolved, &style, layout.child_slot)
                {
                    self.error(&path, error_field(&error), error.to_string());
                }
                self.report.nodes.push(ValidatedLayoutNode {
                    element_path: path.clone(),
                    tag: element.tag.clone(),
                    source_key: element.source_key,
                    slot,
                    sources,
                });
            }
            Err(error) => self.error(&path, error_field(&error), error.to_string()),
        }
        match layout.child_topology {
            LayoutChildTopology::Widgets => {
                for (index, child) in element.children.iter().enumerate() {
                    if layout.child_slot == SlotParentKind::Grid {
                        if let Err(error) = layout_slots::validate_grid_indices(child) {
                            self.error(
                                &element_path(&path, child, index),
                                error_field(&error),
                                error.to_string(),
                            );
                        }
                        if let Ok((resolved, _, _)) = resolve_layout(
                            child,
                            self.styles,
                            self.theme,
                            self.registry.descriptor(&child.tag).as_ref(),
                        ) && let Ok(slot) = layout_slots::parse_overlay_slot(&resolved)
                            && let Err(error) = layout_slots::validate_grid_slot_basis(
                                &resolved,
                                &slot,
                                grid_cell_size,
                            )
                        {
                            self.error(
                                &element_path(&path, child, index),
                                error_field(&error),
                                error.to_string(),
                            );
                        }
                    }
                    self.widget(
                        child,
                        Some(layout.child_slot),
                        element_path(&path, child, index),
                        depth + 1,
                    );
                    if self.report.truncated {
                        break;
                    }
                }
            }
            #[cfg(feature = "descriptions")]
            LayoutChildTopology::DescriptionRegions => {
                for (index, child) in element.children.iter().enumerate() {
                    let child_path = element_path(&path, child, index);
                    if !matches!(child.tag.as_str(), "DescriptionItem" | "Extra") {
                        self.error(
                            &child_path,
                            "tag",
                            "Descriptions expects DescriptionItem or Extra",
                        );
                        continue;
                    }
                    self.region(
                        child,
                        child_path,
                        depth + 1,
                        if child.tag == "DescriptionItem"
                            && (child.attribute("text").is_some()
                                || child.attribute("bind").is_some())
                        {
                            WidgetChildPolicy::None
                        } else {
                            WidgetChildPolicy::Single
                        },
                        false,
                        layout.child_slot,
                    );
                }
            }
            LayoutChildTopology::Data => {
                for (index, child) in element.children.iter().enumerate() {
                    self.data(child, element_path(&path, child, index), depth + 1);
                    if self.report.truncated {
                        break;
                    }
                }
            }
            LayoutChildTopology::SingleContentRegions(allowed) => {
                for (index, child) in element.children.iter().enumerate() {
                    let child_path = element_path(&path, child, index);
                    if !allowed.contains(&child.tag.as_str()) {
                        self.error(
                            &child_path,
                            "tag",
                            "unsupported content region for this parent",
                        );
                        continue;
                    }
                    self.region(
                        child,
                        child_path,
                        depth + 1,
                        WidgetChildPolicy::Single,
                        false,
                        layout.child_slot,
                    );
                    if self.report.truncated {
                        break;
                    }
                }
            }
            LayoutChildTopology::ApplicationRegions => {
                let mut seen = HashSet::new();
                for (index, child) in element.children.iter().enumerate() {
                    let child_path = element_path(&path, child, index);
                    if !matches!(child.tag.as_str(), "Content" | "GlobalOverlays") {
                        self.error(
                            &child_path,
                            "tag",
                            "expected Content or GlobalOverlays region",
                        );
                        continue;
                    }
                    if !seen.insert(child.tag.as_str()) {
                        self.error(&child_path, "tag", "duplicate application region");
                    }
                    let overlays = child.tag == "GlobalOverlays";
                    self.region(
                        child,
                        child_path,
                        depth + 1,
                        if overlays {
                            WidgetChildPolicy::Multiple
                        } else {
                            WidgetChildPolicy::Single
                        },
                        overlays,
                        SlotParentKind::None,
                    );
                    if self.report.truncated {
                        break;
                    }
                }
                if !seen.contains("Content") {
                    self.error(
                        &path,
                        "children",
                        "ApplicationLayerHost requires one Content region",
                    );
                }
            }
        }
    }

    /// 校验内容区域包装及其子节点，并检查全局浮层区域声明的 Overlay 参与合同。
    fn region(
        &mut self,
        element: &UiElement,
        path: String,
        depth: usize,
        policy: WidgetChildPolicy,
        overlays: bool,
        parent: SlotParentKind,
    ) {
        if !self.enter(&path, depth) {
            return;
        }
        self.no_slot_fields(element, &path);
        if let Err(error) = validate_child_count(element, policy) {
            self.error(&path, "children", error.to_string());
        }
        for (index, child) in element.children.iter().enumerate() {
            let child_path = element_path(&path, child, index);
            if overlays
                && self
                    .registry
                    .layout_descriptor(&child.tag)
                    .is_some_and(|layout| {
                        layout
                            .participation
                            .is_some_and(|value| value != LayoutParticipation::Overlay)
                    })
            {
                self.error(
                    &child_path,
                    "layout-participation",
                    "GlobalOverlays requires declared Overlay participation",
                );
            }
            self.widget(child, Some(parent), child_path, depth + 1);
            if self.report.truncated {
                break;
            }
        }
    }

    /// 有界遍历数据条目，仅拒绝非法 Slot；不把数据标签当工厂或完整校验其领域字段。
    fn data(&mut self, element: &UiElement, path: String, depth: usize) {
        if !self.enter(&path, depth) {
            return;
        }
        self.no_slot_fields(element, &path);
        for (index, child) in element.children.iter().enumerate() {
            self.data(child, element_path(&path, child, index), depth + 1);
            if self.report.truncated {
                break;
            }
        }
    }

    /// 解析结构／数据元素的级联布局并拒绝 Slot 字段，因为这些元素没有真实父挂载边。
    fn no_slot_fields(&mut self, element: &UiElement, path: &str) {
        match resolve_layout(element, self.styles, self.theme, None) {
            Ok((element, _, _)) => {
                if let Some(field) = first_slot_field(&element) {
                    self.error(
                        path,
                        field,
                        "structural and data elements have no parent Slot",
                    );
                }
            }
            Err(error) => self.error(path, error_field(&error), error.to_string()),
        }
    }
}

/// 生成带一基索引的诊断路径，并截断过长标签以约束诊断字符串增长。
fn element_path(parent: &str, element: &UiElement, index: usize) -> String {
    // 手工构造的文档即使含超长标签，诊断路径也保持预算约束。
    let tag = element.tag.chars().take(64).collect::<String>();
    format!("{parent}/{tag}[{}]", index + 1)
}

fn first_slot_field(element: &UiElement) -> Option<&str> {
    element
        .attributes
        .keys()
        .find(|field| field.starts_with("slot-"))
        .map(String::as_str)
}

/// 按 CSS、行内和 XML 优先级解析布局字段及其作者来源，不构建 Widget。
pub(super) fn resolve_layout(
    element: &UiElement,
    styles: &StyleSheet,
    theme: &Theme,
    descriptor: Option<&super::WidgetDescriptor>,
) -> Result<(UiElement, ResolvedStyle, BTreeMap<String, StyleSource>), DeclarativeError> {
    let mut style = styles.resolve_with_theme(element, theme)?;
    let mut attributes = element.attributes.clone();
    if let Some(descriptor) = descriptor {
        for (field, raw) in &element.attributes {
            // 父 Slot 在子工厂的样式覆盖之前解析。
            if field.starts_with("slot-")
                || (descriptor.style_properties.contains(field)
                    || (descriptor.builtin
                        && super::styles::supported_fields(&element.tag).contains(&field.as_str()))
                    || style.sources().contains_key(field))
            {
                super::override_widget_attribute(&mut style, &element.tag, field, raw, theme)?;
                if let Some(value) = style.get(field) {
                    attributes.insert(field.clone(), value.to_owned());
                }
            }
        }
    }
    let mut sources = BTreeMap::new();
    for (field, value) in style.properties() {
        if field.starts_with("slot-") || matches!(field.as_str(), "width" | "height") {
            if field.starts_with("slot-") {
                sources.insert(field.clone(), style.source(field));
            }
            attributes
                .entry(field.clone())
                .or_insert_with(|| value.clone());
        }
    }
    for (field, value) in &element.attributes {
        if field.starts_with("slot-") {
            sources.insert(field.clone(), StyleSource::parse(value));
        }
    }
    Ok((
        UiElement {
            tag: element.tag.clone(),
            attributes,
            children: Vec::new(),
            text: String::new(),
            source_key: element.source_key,
        },
        style,
        sources,
    ))
}

/// 按父 Slot 种类与子控件布局能力校验入边；无父 Slot 时拒绝显式 Slot 字段。
pub(super) fn validate_incoming_slot(
    element: &UiElement,
    parent: Option<SlotParentKind>,
    layout: WidgetLayoutDescriptor,
) -> Result<Option<ValidatedSlot>, DeclarativeError> {
    let first_field = first_slot_field(element);
    let Some(parent) = parent else {
        return match first_field {
            Some(field) => Err(build_error(
                element,
                format!("'{field}': document root has no parent Slot"),
            )),
            None => Ok(None),
        };
    };
    if first_field.is_none()
        && matches!(
            parent,
            SlotParentKind::Grid | SlotParentKind::Dock | SlotParentKind::Wrap
        )
    {
        return Ok(None);
    }
    let (slot, exact) = match parent {
        SlotParentKind::Anchor => {
            let slot = layout_slots::parse_anchor_slot(element)?;
            let exact = slot.item.size.width != LayoutLength::Auto
                || slot.item.size.height != LayoutLength::Auto
                || matches!(slot.x, AnchorAxis::Stretch { .. })
                || matches!(slot.y, AnchorAxis::Stretch { .. })
                || slot.item.limits != Default::default();
            (ValidatedSlot::Anchor(slot), exact)
        }
        SlotParentKind::Overlay | SlotParentKind::Grid | SlotParentKind::Dock => {
            let slot = layout_slots::parse_overlay_slot(element)?;
            let exact = slot.item.size.width != LayoutLength::Auto
                || slot.item.size.height != LayoutLength::Auto
                || slot.horizontal == Align::Stretch
                || slot.vertical == Align::Stretch
                || slot.item.limits != Default::default();
            (ValidatedSlot::Overlay(slot), exact)
        }
        SlotParentKind::HorizontalLinear | SlotParentKind::VerticalLinear => {
            if first_field.is_none() {
                return Ok(None);
            }
            let slot = layout_slots::parse_linear_slot(element)?;
            let main = if parent == SlotParentKind::HorizontalLinear {
                slot.item.size.width
            } else {
                slot.item.size.height
            };
            if slot.grow > 0.0 && main != LayoutLength::Auto {
                return Err(build_error(
                    element,
                    "'slot-grow' requires Auto on the parent's main axis",
                ));
            }
            if layout.participation != Some(LayoutParticipation::Flow) {
                return Err(build_error(
                    element,
                    "'slot': linear Slots require declared Flow participation",
                ));
            }
            let exact = slot.item.size.width != LayoutLength::Auto
                || slot.item.size.height != LayoutLength::Auto
                || slot.grow > 0.0
                || slot.cross_align == Align::Stretch
                || slot.item.limits != Default::default();
            (ValidatedSlot::Linear(slot), exact)
        }
        SlotParentKind::Wrap => {
            let slot = layout_slots::parse_item_slot(element)?;
            if layout.participation != Some(LayoutParticipation::Flow) {
                return Err(build_error(
                    element,
                    "'slot': Wrap Slots require declared Flow participation",
                ));
            }
            let exact = slot.size.width != LayoutLength::Auto
                || slot.size.height != LayoutLength::Auto
                || slot.limits != Default::default();
            (ValidatedSlot::Item(slot), exact)
        }
        SlotParentKind::Canvas => {
            let slot = layout_slots::parse_canvas_slot(element)?;
            let exact = slot.width != LayoutLength::Auto || slot.height != LayoutLength::Auto;
            (ValidatedSlot::Canvas(slot), exact)
        }
        SlotParentKind::None | SlotParentKind::Unsupported => {
            return match first_field {
                Some(field) => Err(build_error(
                    element,
                    format!("'{field}': parent has no implemented typed Slot schema"),
                )),
                None => Ok(None),
            };
        }
    };
    if exact && layout.capability != WidgetLayoutCapability::Slot {
        return Err(build_error(
            element,
            format!(
                "'{}': exact Slot arrangement is {:?} for <{}>",
                exact_request_field(slot),
                layout.capability,
                element.tag,
            ),
        ));
    }
    Ok(Some(slot))
}

fn exact_request_field(slot: ValidatedSlot) -> &'static str {
    if let ValidatedSlot::Canvas(slot) = slot {
        return if slot.width != LayoutLength::Auto {
            "slot-width"
        } else {
            "slot-height"
        };
    }
    let item = match slot {
        ValidatedSlot::Anchor(slot) => slot.item,
        ValidatedSlot::Overlay(slot) => slot.item,
        ValidatedSlot::Linear(slot) => slot.item,
        ValidatedSlot::Item(slot) => slot,
        ValidatedSlot::Canvas(_) => unreachable!(),
    };
    if item.size.width != LayoutLength::Auto {
        "slot-width"
    } else if item.size.height != LayoutLength::Auto {
        "slot-height"
    } else if item.limits.min.x > 0.0 {
        "slot-min-width"
    } else if item.limits.min.y > 0.0 {
        "slot-min-height"
    } else if item.limits.max[0].is_some() {
        "slot-max-width"
    } else if item.limits.max[1].is_some() {
        "slot-max-height"
    } else {
        match slot {
            ValidatedSlot::Anchor(slot) if matches!(slot.x, AnchorAxis::Stretch { .. }) => "slot-x",
            ValidatedSlot::Anchor(_) => "slot-y",
            ValidatedSlot::Overlay(slot) if slot.horizontal == Align::Stretch => "slot-align-x",
            ValidatedSlot::Overlay(_) => "slot-align-y",
            ValidatedSlot::Linear(slot) if slot.grow > 0.0 => "slot-grow",
            ValidatedSlot::Linear(_) => "slot-cross-align",
            ValidatedSlot::Item(_) | ValidatedSlot::Canvas(_) => "slot-width",
        }
    }
}

/// 按父 Slot 类别复用实际布局解析器校验尺寸基准、间距与排列字段，不调用 Widget 工厂。
pub(super) fn validate_container_fields(
    element: &UiElement,
    style: &ResolvedStyle,
    parent: SlotParentKind,
) -> Result<(), DeclarativeError> {
    match parent {
        SlotParentKind::Anchor | SlotParentKind::Overlay => {
            if let Some(raw) = property(element, style, "padding") {
                layout_slots::parse_insets(element, "padding", raw)?;
            }
        }
        SlotParentKind::HorizontalLinear | SlotParentKind::VerticalLinear => {
            layout_slots::container_padding(element, style)?;
            if property(element, style, "gap").is_some()
                && property(element, style, "spacing").is_some()
            {
                return Err(build_error(
                    element,
                    "'gap' and 'spacing' cannot both be specified",
                ));
            }
            for field in ["gap", "spacing"] {
                if let Some(value) = number(element, style, field)?
                    && (!value.is_finite() || value < 0.0)
                {
                    return Err(build_error(
                        element,
                        format!("'{field}' requires finite nonnegative pixels"),
                    ));
                }
            }
            if let Some(value) = property(element, style, "distribution")
                && !matches!(value, "start" | "center" | "end" | "space-between")
            {
                return Err(build_error(
                    element,
                    "'distribution' must be start, center, end or space-between",
                ));
            }
        }
        SlotParentKind::Grid | SlotParentKind::Wrap => {
            layout_slots::container_padding(element, style)?;
            layout_slots::container_gap(element, style)?;
            layout_slots::nonnegative_vector(element, style, "spacing")?;
            if parent == SlotParentKind::Grid {
                layout_slots::nonnegative_vector(element, style, "cell-size")?;
                if element.tag == "UniformGridPanel" {
                    layout_slots::uniform_columns(element)?;
                }
            }
        }
        SlotParentKind::Dock => {
            layout_slots::container_padding(element, style)?;
        }
        SlotParentKind::Canvas => {
            layout_slots::nonnegative_vector(element, style, "padding")?;
            layout_slots::nonnegative_vector(element, style, "content-size")?;
        }
        SlotParentKind::None | SlotParentKind::Unsupported => {}
    }
    Ok(())
}

fn error_field(error: &DeclarativeError) -> String {
    let message = match error {
        DeclarativeError::Build { message, .. } => message.as_str(),
        _ => return "style".into(),
    };
    let quoted = message.split('\'').nth(1).unwrap_or("layout");
    let field = quoted.strip_prefix("item.").unwrap_or(quoted);
    match field {
        "size.width" => "slot-width",
        "size.height" => "slot-height",
        "limits.min.width" => "slot-min-width",
        "limits.min.height" => "slot-min-height",
        "limits.max.width" => "slot-max-width",
        "limits.max.height" => "slot-max-height",
        "pivot.x" => "slot-pivot-x",
        "pivot.y" => "slot-pivot-y",
        "grow" => "slot-grow",
        "cross_align" => "slot-cross-align",
        _ if field.starts_with("margin.") => "slot-margin",
        _ if field.starts_with("x.") => "slot-x",
        _ if field.starts_with("y.") => "slot-y",
        _ => field,
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::super::{LayoutUnit, SlotFieldType, WidgetDescriptor};
    use super::*;
    use math::Vec2;

    fn check(xml: &str, css: &str) -> LayoutValidationReport {
        validate_layout_document(
            &UiDocument::parse(xml).unwrap(),
            &StyleSheet::parse(css).unwrap(),
            &WidgetFactoryRegistry::new(),
            &Theme::default(),
        )
    }

    #[test]
    fn metadata_describes_actual_slot_capability_and_parent_fields() {
        let registry = WidgetFactoryRegistry::new();
        assert_eq!(
            registry.layout_descriptor("Button").unwrap().capability,
            WidgetLayoutCapability::Slot
        );
        // Text、Image 已独立迁入 LayoutSupport::Slot 合同。
        assert_eq!(
            registry.layout_descriptor("Text").unwrap().capability,
            WidgetLayoutCapability::Slot
        );
        assert_eq!(
            registry.layout_descriptor("Image").unwrap().capability,
            WidgetLayoutCapability::Slot
        );
        let fields = registry.slot_fields("AnchorPanel");
        let width = fields
            .iter()
            .find(|field| field.name == "slot-width")
            .unwrap();
        assert_eq!(width.value_type, SlotFieldType::Length);
        assert_eq!(width.default_value, Some("auto"));
        assert!(width.units.contains(&LayoutUnit::Percent));
        assert!(width.bindable);
        assert!(fields.iter().any(|field| field.name == "slot-x"));
        assert!(!fields.iter().any(|field| field.name == "slot-grow"));
        assert!(!registry.slot_fields("DockPanel").is_empty());
        assert_eq!(
            registry.layout_descriptor("DockPanel").unwrap().child_slot,
            SlotParentKind::Dock
        );
    }

    #[test]
    fn normalized_slots_use_xml_over_css_and_preserve_provenance() {
        let report = check(
            r#"<OverlayPanel><Button class="item" slot-width="25%" slot-margin="2px 4px"/></OverlayPanel>"#,
            ".item { slot-width: 75%; slot-height: 30px; }",
        );
        assert!(report.is_valid(), "{:?}", report.diagnostics);
        let child = &report.nodes[1];
        let Some(ValidatedSlot::Overlay(slot)) = child.slot else {
            panic!("overlay slot");
        };
        assert_eq!(slot.item.size.width, LayoutLength::Percent(0.25));
        assert_eq!(slot.item.size.height, LayoutLength::Pixels(30.0));
        assert_eq!(slot.item.margin.total(), Vec2::new(8.0, 4.0));
        assert_eq!(child.element_path, "/OverlayPanel[1]/Button[1]");
        assert_eq!(
            child.sources["slot-width"],
            StyleSource::Literal("25%".into())
        );
        assert!(child.source_key.is_some());
    }

    #[test]
    fn errors_identify_parent_specific_fields_and_root_slots() {
        for (xml, field) in [
            (r#"<Button slot-width="100px"/>"#, "slot-width"),
            (
                r#"<AnchorPanel><Button slot-grow="1"/></AnchorPanel>"#,
                "slot-grow",
            ),
            (
                r#"<VBox><Button slot-align-x="center"/></VBox>"#,
                "slot-align-x",
            ),
            (
                r#"<OverlayPanel><Button slot-min-width="200" slot-max-width="100"/></OverlayPanel>"#,
                "slot-max-width",
            ),
            (
                r#"<GridPanel><Button slot-width="50%"/></GridPanel>"#,
                "slot-width",
            ),
        ] {
            let report = check(xml, "");
            assert!(!report.is_valid(), "{xml}");
            assert_eq!(
                report.diagnostics[0].field, field,
                "{xml}: {:?}",
                report.diagnostics
            );
            assert!(report.diagnostics[0].element_path.starts_with('/'));
        }
    }

    #[test]
    fn all_builtin_widgets_declare_slot_capability() {
        let registry = WidgetFactoryRegistry::new();
        for descriptor in registry.descriptors() {
            if !descriptor.builtin {
                continue;
            }
            let layout = registry.layout_descriptor(&descriptor.tag).unwrap();
            assert_eq!(
                layout.capability,
                WidgetLayoutCapability::Slot,
                "builtin widget '{}' must declare WidgetLayoutCapability::Slot",
                descriptor.tag
            );
        }
    }

    #[test]
    fn legacy_minimum_and_linear_main_axis_conflicts_are_rejected() {
        let mut registry = WidgetFactoryRegistry::new();
        registry
            .register("LegacyStub", |_el, _style| {
                unreachable!("layout validation must never invoke custom factories")
            })
            .unwrap();
        registry
            .register_layout_descriptor(
                "LegacyStub",
                WidgetLayoutDescriptor {
                    capability: WidgetLayoutCapability::LegacyIntrinsic,
                    ..WidgetLayoutDescriptor::default()
                },
            )
            .unwrap();
        let legacy = validate_layout_document(
            &UiDocument::parse(r#"<AnchorPanel><LegacyStub slot-min-width="200"/></AnchorPanel>"#)
                .unwrap(),
            &StyleSheet::default(),
            &registry,
            &Theme::default(),
        );
        assert!(!legacy.is_valid());
        assert!(legacy.diagnostics[0].message.contains("LegacyIntrinsic"));
        let horizontal = check(
            r#"<HBox><Button slot-grow="1" slot-width="50"/></HBox>"#,
            "",
        );
        assert_eq!(horizontal.diagnostics[0].field, "slot-grow");
        let vertical = check(
            r#"<VBox><Button slot-grow="1" slot-height="50"/></VBox>"#,
            "",
        );
        assert_eq!(vertical.diagnostics[0].field, "slot-grow");
        assert!(
            check(
                r#"<HBox><Button slot-grow="1" slot-height="50"/></HBox>"#,
                ""
            )
            .is_valid()
        );
    }

    #[test]
    fn child_count_and_structural_regions_do_not_call_widget_factories() {
        let invalid = check("<Frame><Button/><Button/></Frame>", "");
        assert_eq!(invalid.diagnostics[0].field, "children");
        let valid = check(
            r#"<ApplicationLayerHost><Content><TabView><Tab title="A"><OverlayPanel><Label slot-width="50%"/></OverlayPanel></Tab></TabView></Content><GlobalOverlays><Modal><Label/></Modal></GlobalOverlays></ApplicationLayerHost>"#,
            "",
        );
        assert!(valid.is_valid(), "{:?}", valid.diagnostics);
        assert!(
            valid
                .nodes
                .iter()
                .any(|node| node.tag == "Label" && node.slot.is_some())
        );
        assert!(
            !valid
                .nodes
                .iter()
                .any(|node| matches!(node.tag.as_str(), "Content" | "Tab"))
        );
        // Item 的标签和 key 由所属工厂校验，此布局遍历不重复处理。
        assert!(check("<Menu><MenuItem key='a' label='A'/></Menu>", "").is_valid());
    }

    #[test]
    fn custom_factories_are_never_called_and_need_an_exact_layout_declaration() {
        let mut registry = WidgetFactoryRegistry::new();
        registry
            .register_descriptor(WidgetDescriptor::custom("Custom"), |_, _| {
                panic!("pure layout validation must not invoke factories")
            })
            .unwrap();
        let styles = StyleSheet::default();
        let theme = Theme::default();
        assert!(
            validate_layout_document(
                &UiDocument::parse("<Custom/>").unwrap(),
                &styles,
                &registry,
                &theme
            )
            .is_valid()
        );
        let document =
            UiDocument::parse("<OverlayPanel><Custom slot-width='200'/></OverlayPanel>").unwrap();
        let unknown = validate_layout_document(&document, &styles, &registry, &theme);
        assert!(!unknown.is_valid());
        assert!(unknown.diagnostics[0].message.contains("Unknown"));
        registry
            .register_layout_descriptor(
                "Custom",
                WidgetLayoutDescriptor {
                    capability: WidgetLayoutCapability::Slot,
                    participation: Some(LayoutParticipation::Flow),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(validate_layout_document(&document, &styles, &registry, &theme).is_valid());
        assert!(
            registry
                .register_layout_descriptor("Button", WidgetLayoutDescriptor::default())
                .is_err()
        );
    }

    #[test]
    fn validation_accepts_dynamic_slot_sources() {
        let report = check(
            "<OverlayPanel><Button class='item'/></OverlayPanel>",
            ".item { slot-width: token(metric.corner-radius); }",
        );
        assert!(report.is_valid());
        assert_eq!(
            report.nodes[1].sources["slot-width"],
            StyleSource::ThemeToken("metric.corner-radius".into())
        );
        let override_report = check(
            "<OverlayPanel><Button class='item' slot-width='20px'/></OverlayPanel>",
            ".item { slot-width: 100%; }",
        );
        assert!(override_report.is_valid());
    }

    #[test]
    fn pure_layout_success_does_not_claim_complete_widget_property_validation() {
        let report = check("<Button unrelated-custom-parameter='not-validated'/>", "");
        assert!(report.is_valid());
        assert_eq!(report.nodes.len(), 1);
    }

    #[test]
    fn traversal_and_diagnostics_have_explicit_budgets() {
        let mut root = UiDocument::parse("<Button/>").unwrap().root;
        for _ in 0..=MAX_DEPTH {
            root = UiElement {
                source_key: None,
                tag: "Frame".into(),
                attributes: BTreeMap::new(),
                children: vec![root],
                text: String::new(),
            };
        }
        let report = validate_layout_document(
            &UiDocument { root },
            &StyleSheet::default(),
            &WidgetFactoryRegistry::new(),
            &Theme::default(),
        );
        assert!(report.truncated);
        assert!(!report.is_valid());
        assert_eq!(report.diagnostics.last().unwrap().field, "document");

        let xml = format!("<VBox>{}</VBox>", "<Unknown/>".repeat(MAX_DIAGNOSTICS + 1));
        let report = check(&xml, "");
        assert!(report.truncated);
        assert_eq!(report.diagnostics.len(), MAX_DIAGNOSTICS);
    }
}
