//! Shared lowering and EUI semantic validation over neutral UI trees.
use crate::{EuiSlot, EuiSlotExt};
use cell_ui::{LayoutBudget, StoredSlot, UiLayoutNode, UiNodeId, UiResourceMountPlan};
use eui::declarative::{
    LayoutChildTopology, SlotParentKind, SourceElementKey, StyleSheet, UiDocument, UiElement,
    WidgetChildPolicy, WidgetDescriptor, WidgetFactoryRegistry, WidgetLayoutCapability,
};
use eui::layout::{LayoutError, LayoutLength};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq)]
pub struct LoweredUiDocument<R> {
    pub resource_mounts: Vec<UiResourceMountPlan<R>>,
    pub document: UiDocument,
    pub sources: BTreeMap<SourceElementKey, UiNodeId>,
}
/// Borrowed domain values. Only `validate`/`parts` accept untrusted trees.
/// `lower_root_with_keys` requires a previously validated tree and matching keys.
pub struct UiTree<'a, R> {
    pub root: UiNodeId,
    pub nodes: &'a BTreeMap<UiNodeId, UiLayoutNode<R>>,
    pub title: &'a str,
    pub stylesheet: &'a str,
}
impl<R: Clone> UiTree<'_, R> {
    pub fn validate(
        &self,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<(), LayoutError> {
        cell_ui::runtime::validate_structure(
            self.root,
            self.nodes,
            self.title,
            self.stylesheet,
            budget,
        )
        .map_err(|e| error(e.field, e.reason))?;
        let styles =
            StyleSheet::parse(self.stylesheet).map_err(|e| error("stylesheet", e.to_string()))?;
        for node in self.nodes.values() {
            validate_record(
                node,
                node.children.len(),
                &node.children,
                &styles,
                registry,
                |id| self.nodes.get(&id),
            )?;
        }
        let lowered = self.lower_root_with_keys(self.root, &self.source_keys());
        let report = eui::validate_layout_document(
            &lowered.document,
            &styles,
            registry,
            &eui::Theme::default(),
        );
        if !report.is_valid() {
            return Err(error(
                "layout",
                report
                    .diagnostics
                    .first()
                    .map(ToString::to_string)
                    .unwrap_or_else(|| "pure layout validation budget exceeded".into()),
            ));
        }
        Ok(())
    }
    pub fn parts(
        &self,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Vec<LoweredUiDocument<R>>, LayoutError> {
        self.validate(registry, budget)?;
        let keys = self.source_keys();
        let mut pending = vec![self.root];
        let mut parts = Vec::new();
        while let Some(root) = pending.pop() {
            let part = self.lower_root_with_keys(root, &keys);
            pending.extend(
                part.resource_mounts
                    .iter()
                    .flat_map(|m| m.contents.iter().map(|l| l.child)),
            );
            parts.push(part);
        }
        Ok(parts)
    }
    pub fn source_keys(&self) -> BTreeMap<UiNodeId, SourceElementKey> {
        self.nodes
            .keys()
            .enumerate()
            .map(|(index, id)| (*id, SourceElementKey::new(index as u64 + 1)))
            .collect()
    }
    pub fn lower_root_with_keys(
        &self,
        root: UiNodeId,
        keys: &BTreeMap<UiNodeId, SourceElementKey>,
    ) -> LoweredUiDocument<R> {
        let mut sources = BTreeMap::new();
        let mut resource_mounts = Vec::new();
        let mut elements = BTreeMap::new();
        let mut rendered = Vec::new();
        let mut pending = vec![root];
        while let Some(id) = pending.pop() {
            rendered.push(id);
            if self.nodes[&id].resource_instance.is_none() {
                pending.extend(self.nodes[&id].children.iter().rev().map(|l| l.child));
            }
        }
        for id in rendered.into_iter().rev() {
            let node = &self.nodes[&id];
            sources.insert(keys[&id], id);
            if let Some(instance) = &node.resource_instance {
                resource_mounts.push(UiResourceMountPlan {
                    node: id,
                    instance: instance.instance,
                    resource: instance.resource.clone(),
                    properties: instance.properties.clone(),
                    contents: node.children.clone(),
                });
            }
            let children = node
                .children
                .iter()
                .filter(|_| node.resource_instance.is_none())
                .map(|link| {
                    let mut element: UiElement =
                        elements.remove(&link.child).expect("validated child");
                    element.attributes.extend(link.slot.to_attributes());
                    if let StoredSlot::Dock { region, .. } = link.slot {
                        let mut wrapper = dock_head(link.slot, region);
                        wrapper.source_key = Some(SourceElementKey::new(
                            2 * self.nodes.len() as u64 + keys[&link.child].value(),
                        ));
                        wrapper.children.push(element);
                        wrapper
                    } else {
                        element
                    }
                })
                .collect();
            let mut element = widget_head(node);
            element.source_key = Some(keys[&id]);
            element.children = children;
            // Incoming Slot fields belong on the visible outer element.
            let element = if node.visible {
                element
            } else {
                let mut wrapper = hidden_head();
                wrapper.source_key = Some(SourceElementKey::new(
                    self.nodes.len() as u64 + keys[&id].value(),
                ));
                wrapper.children.push(element);
                wrapper
            };
            elements.insert(id, element);
        }
        LoweredUiDocument {
            document: UiDocument {
                root: elements.remove(&root).expect("validated root"),
            },
            sources,
            resource_mounts,
        }
    }
}
/// Author-controlled element lowered into this document part. The resource
/// source and caller contents remain separate mounts.
pub fn render_tag<R>(node: &UiLayoutNode<R>) -> &str {
    if node.resource_instance.is_some() {
        "OverlayPanel"
    } else {
        &node.tag
    }
}
fn widget_head<R>(node: &UiLayoutNode<R>) -> UiElement {
    let mut attributes = node.attributes.clone();
    attributes.insert("id".into(), node.name.clone());
    if !node.text.is_empty() {
        attributes.insert("text".into(), node.text.clone());
    }
    UiElement {
        tag: render_tag(node).into(),
        text: node.text.clone(),
        attributes,
        children: Vec::new(),
        source_key: None,
    }
}

/// Exact lowered head extent, with no subtree, map or temporary String.
pub fn authoring_input_shape<R>(
    node: &UiLayoutNode<R>,
    incoming: Option<StoredSlot>,
) -> Option<eui::declarative::AuthoringInputShape> {
    let tag = if node.resource_instance.is_some() {
        "OverlayPanel"
    } else {
        &node.tag
    };
    let mut shape =
        eui::declarative::AuthoringInputShape::widget(tag, node.name.len(), &node.text)?;
    for (k, v) in &node.attributes {
        shape.add_widget_attribute(k, v)?;
    }
    if let Some(slot) = incoming {
        shape.add_slot_fields(crate::slot::authoring_slot_shape(slot))?;
    }
    Some(shape)
}

/// The generated Visibility shell contains its real state field and incoming edge.
pub fn hidden_input_shape(incoming: Option<StoredSlot>) -> eui::declarative::AuthoringInputShape {
    let mut shape = eui::declarative::AuthoringInputShape {
        text_bytes: "Visibility".len() as u64,
        fields: Some(Default::default()),
        ..Default::default()
    };
    shape
        .add_widget_attribute("state", "hidden")
        .expect("fixed wrapper");
    if let Some(slot) = incoming {
        shape
            .add_slot_fields(crate::slot::authoring_slot_shape(slot))
            .expect("bounded slot");
    }
    shape
}

fn hidden_head() -> UiElement {
    UiElement {
        source_key: None,
        tag: "Visibility".into(),
        text: String::new(),
        attributes: BTreeMap::from([("state".into(), "hidden".into())]),
        children: Vec::new(),
    }
}
fn dock_head(slot: StoredSlot, region: cell_ui::StoredDockRegion) -> UiElement {
    UiElement {
        source_key: None,
        tag: region.tag().into(),
        text: String::new(),
        attributes: slot.dock_region_attributes(),
        children: Vec::new(),
    }
}

/// Validates an edited node and its actual direct edges, reading child heads
/// from the same candidate source. Source identity, parent uniqueness, document
/// limits, name uniqueness and validation of the incoming parent are caller
/// responsibilities. No descendants are recursively materialized. `false`
/// requests a separately admitted full pass before any opaque factory runs.
pub fn validate_local_authoring<'a, R: 'a>(
    node: &UiLayoutNode<R>,
    incoming: Option<StoredSlot>,
    styles: &StyleSheet,
    registry: &WidgetFactoryRegistry,
    lookup: impl Fn(UiNodeId) -> Option<&'a UiLayoutNode<R>>,
) -> Result<bool, LayoutError> {
    validate_local_authoring_links(
        node,
        node.children.len(),
        &node.children,
        incoming,
        styles,
        registry,
        lookup,
    )
}

/// Checks a caller-proven changed edge set, with the real total cardinality.
/// An edit to parent fields affecting existing edges (such as grid cell-size)
/// must include those edges. The caller verifies uniqueness against unaffected
/// siblings using current identity, Grid occupancy and Dock-region indexes.
pub fn validate_local_authoring_links<'a, R: 'a>(
    node: &UiLayoutNode<R>,
    child_count: usize,
    changed_links: &[cell_ui::ChildLink],
    incoming: Option<StoredSlot>,
    styles: &StyleSheet,
    registry: &WidgetFactoryRegistry,
    lookup: impl Fn(UiNodeId) -> Option<&'a UiLayoutNode<R>>,
) -> Result<bool, LayoutError> {
    if changed_links.len() > child_count {
        return Err(error("children", "edge closure exceeds child count"));
    }
    let diagnostic = |e: eui::DeclarativeError| error("layout", e.to_string());
    let supported = |tag: &str| registry.authoring_contract(tag).is_some_and(|c| c.local);
    if !supported(render_tag(node)) || (!node.visible && !supported("Visibility")) {
        return Ok(false);
    }
    for link in changed_links {
        let child =
            lookup(link.child).ok_or_else(|| error("children", "child identity does not exist"))?;
        if !supported(render_tag(child)) || (!child.visible && !supported("Visibility")) {
            return Ok(false);
        }
    }
    validate_record(node, child_count, changed_links, styles, registry, &lookup)?;
    let mut own = widget_head(node);
    if !node.visible {
        let mut wrapper = hidden_head();
        if let Some(slot) = incoming {
            wrapper.attributes.extend(slot.to_attributes())
        }
        let Some(wrapper_layout) = registry
            .validate_authoring_node(&wrapper, 1, styles)
            .map_err(diagnostic)?
        else {
            return Ok(false);
        };
        if incoming.is_none() {
            registry
                .validate_authoring_edge(None, &wrapper, styles)
                .map_err(diagnostic)?;
        }
        registry
            .validate_authoring_edge(Some(wrapper_layout), &own, styles)
            .map_err(diagnostic)?;
    } else if let Some(slot) = incoming {
        own.attributes.extend(slot.to_attributes());
    } else {
        registry
            .validate_authoring_edge(None, &own, styles)
            .map_err(diagnostic)?;
    }
    let mounted = node.resource_instance.is_some();
    let rendered_children = if mounted { 0 } else { child_count };
    let Some(parent) = registry
        .validate_authoring_node(&own, rendered_children, styles)
        .map_err(diagnostic)?
    else {
        return Ok(false);
    };
    if mounted {
        // The mount head has no rendered children. Its caller-owned subtrees
        // have each been lowered as roots, with the foreign Slot authenticated
        // by the Project composition rule.
        return Ok(true);
    }
    for link in changed_links {
        let child =
            lookup(link.child).ok_or_else(|| error("children", "child identity does not exist"))?;
        let mut head = if child.visible {
            widget_head(child)
        } else {
            hidden_head()
        };
        head.attributes.extend(link.slot.to_attributes());
        if let StoredSlot::Dock { region, .. } = link.slot {
            registry
                .validate_authoring_region(&dock_head(link.slot, region), styles)
                .map_err(diagnostic)?;
        }
        registry
            .validate_authoring_edge(Some(parent), &head, styles)
            .map_err(diagnostic)?;
    }
    Ok(true)
}

/// Record-level contracts shared by full-tree and incremental validation.
/// The caller owns the graph invariants and document-wide limits.
fn validate_record<'a, R: 'a>(
    node: &UiLayoutNode<R>,
    child_count: usize,
    changed_links: &[cell_ui::ChildLink],
    styles: &StyleSheet,
    registry: &WidgetFactoryRegistry,
    lookup: impl Fn(UiNodeId) -> Option<&'a UiLayoutNode<R>>,
) -> Result<(), LayoutError> {
    let id = node.id;
    if node.resource_instance.is_some()
        && node
            .attributes
            .contains_key(WidgetDescriptor::RENDER_SURFACE_ATTRIBUTE)
    {
        return Err(error(
            format!("node.{id}.attributes.render-surface"),
            "the source UI owns its render-surface hints",
        ));
    }
    for key in node.attributes.keys() {
        if bypass_attribute_for(&node.tag, key) {
            return Err(error(
                format!("node.{id}.attributes.{key}"),
                "layout and node identity/content must use their typed fields",
            ));
        }
    }
    let render_tag = if node.resource_instance.is_some() {
        "OverlayPanel"
    } else {
        &node.tag
    };
    let descriptor = registry.descriptor_ref(render_tag).ok_or_else(|| {
        if let Some(feature) = WidgetFactoryRegistry::unavailable_feature(render_tag) {
            error(
                "node.tag",
                format!(
                    "{} is not compiled; enable the {feature} Cargo feature",
                    node.tag
                ),
            )
        } else {
            error("node.tag", format!("unknown widget {}", node.tag))
        }
    })?;
    let layout = registry
        .layout_descriptor(render_tag)
        .ok_or_else(|| error("node.tag", "missing layout descriptor"))?;
    if layout.capability != WidgetLayoutCapability::Slot {
        return Err(error(
            "node.tag",
            format!("{} has no exact author layout contract", node.tag),
        ));
    }
    if layout.child_topology != LayoutChildTopology::Widgets
        && layout.child_slot != SlotParentKind::Dock
    {
        return Err(error(
            "node.children",
            "data/region topology is not representable by current widget links",
        ));
    }
    if !registry.supports_authoring(render_tag) {
        return Err(error(
            "node.tag",
            "widget has no trusted pure author property contract",
        ));
    }
    match descriptor.child_policy {
        WidgetChildPolicy::None if child_count != 0 => {
            return Err(error("node.children", "leaf cannot have children"));
        }
        WidgetChildPolicy::Single if child_count != 1 => {
            return Err(error("node.children", "exactly one child required"));
        }
        WidgetChildPolicy::OptionalSingle if child_count > 1 => {
            return Err(error("node.children", "at most one child allowed"));
        }
        WidgetChildPolicy::KeyedMultiple if layout.child_slot != SlotParentKind::Dock => {
            return Err(error("node.children", "keyed data topology is unsupported"));
        }
        _ => {}
    }
    let mut element = UiElement {
        source_key: None,
        tag: render_tag.into(),
        attributes: node.attributes.clone(),
        children: Vec::new(),
        text: node.text.clone(),
    };
    element.attributes.insert("id".into(), node.name.clone());
    registry
        .validate_author_properties(&element)
        .map_err(|e| error("node.attributes", e.to_string()))?;
    let resolved = styles
        .resolve(&element)
        .map_err(|e| error("stylesheet", e.to_string()))?;
    registry
        .validate_author_style(&element, &resolved)
        .map_err(|e| error("node.style", e.to_string()))?;
    if let Some(key) = resolved
        .properties()
        .keys()
        .find(|key| layout_bypass(key) && !control_size_field(&node.tag, key))
    {
        return Err(error(
            format!("stylesheet.{key}"),
            "effective external layout must be stored on the parent link",
        ));
    }
    let mut regions = BTreeSet::new();
    let mut cells = BTreeSet::new();
    if node.tag == "UniformGridPanel"
        && node
            .attributes
            .get("columns")
            .is_some_and(|raw| raw.parse::<u32>().map_or(true, |n| n == 0 || n > 65536))
    {
        return Err(error("columns", "UniformGrid columns must be 1..=65536"));
    }
    for link in changed_links {
        match link.slot {
            StoredSlot::Dock { region, .. } if !regions.insert(region) => {
                return Err(error(
                    "dock.region",
                    "each Dock region can contain only one child",
                ));
            }
            StoredSlot::Grid { row, column, .. } if !cells.insert((row, column)) => {
                return Err(error(
                    "grid.cell",
                    "each author grid cell can contain only one child",
                ));
            }
            _ => {}
        }
        if node.resource_instance.is_some() {
            if link.public_slot.is_none() {
                return Err(error(
                    "public_slot",
                    "caller content must name its declared public Slot",
                ));
            }
            link.slot.validate()?;
        } else {
            if link.public_slot.is_some() {
                return Err(error(
                    "public_slot",
                    "only resource-instance caller edges name foreign public slots",
                ));
            }
            let child = lookup(link.child)
                .ok_or_else(|| error("children", "child identity does not exist"))?;
            validate_slot_parent(
                registry,
                &node.tag,
                if child.resource_instance.is_some() {
                    "OverlayPanel"
                } else {
                    &child.tag
                },
                link.slot,
            )?;
        }
    }
    Ok(())
}

pub fn validate_slot_parent(
    registry: &WidgetFactoryRegistry,
    parent_tag: &str,
    child_tag: &str,
    slot: StoredSlot,
) -> Result<(), LayoutError> {
    let parent = registry
        .layout_descriptor(parent_tag)
        .ok_or_else(|| error("parent", "unregistered parent"))?;
    let child = registry
        .layout_descriptor(child_tag)
        .ok_or_else(|| error("child", "unregistered child"))?;
    if child.capability != WidgetLayoutCapability::Slot {
        return Err(error("child", "child cannot accept exact stored layout"));
    }
    let descriptor = registry
        .descriptor_ref(parent_tag)
        .ok_or_else(|| error("parent", "unregistered parent"))?;
    if descriptor.child_policy == WidgetChildPolicy::None {
        return Err(error("parent", "leaf cannot have children"));
    }
    let valid = match (parent.child_slot, slot.to_eui()?) {
        (SlotParentKind::None, EuiSlot::Content) => matches!(
            descriptor.child_policy,
            WidgetChildPolicy::Single | WidgetChildPolicy::OptionalSingle
        ),
        (SlotParentKind::Grid, EuiSlot::Grid { .. })
        | (SlotParentKind::Wrap, EuiSlot::Wrap(_))
        | (SlotParentKind::Dock, EuiSlot::Dock { .. })
        | (SlotParentKind::Anchor, EuiSlot::Anchor(_))
        | (SlotParentKind::Overlay, EuiSlot::Overlay(_))
        | (SlotParentKind::Canvas, EuiSlot::Canvas(_)) => true,
        (SlotParentKind::HorizontalLinear, EuiSlot::Linear(value)) => {
            value.grow == 0.0 || value.item.size.width == LayoutLength::Auto
        }
        (SlotParentKind::VerticalLinear, EuiSlot::Linear(value)) => {
            value.grow == 0.0 || value.item.size.height == LayoutLength::Auto
        }
        _ => false,
    };
    if !valid {
        return Err(error(
            "slot",
            "slot kind or main-axis growth does not match parent contract (when grow > 0, main-axis size must be Auto: width=Auto in HBox, height=Auto in VBox)",
        ));
    }
    Ok(())
}
fn error(field: impl Into<String>, reason: impl Into<String>) -> LayoutError {
    LayoutError::new(field, reason)
}
pub fn layout_bypass(key: &str) -> bool {
    let key = key.trim().to_ascii_lowercase().replace('_', "-");
    key.starts_with("slot-")
        || matches!(
            key.as_str(),
            "row"
                | "column"
                | "min-size"
                | "max-size"
                | "resizable"
                | "x"
                | "y"
                | "position"
                | "size"
                | "bounds"
                | "width"
                | "height"
                | "min-width"
                | "min-height"
                | "max-width"
                | "max-height"
                | "margin"
                | "left"
                | "right"
                | "top"
                | "bottom"
        )
}
fn control_size_field(tag: &str, key: &str) -> bool {
    (matches!(
        tag,
        "TextInput" | "TimePicker" | "Switch" | "ProgressBar" | "BorderBeam"
    ) && key == "size")
        || (tag == "SizeBox"
            && matches!(
                key,
                "width" | "height" | "min-width" | "min-height" | "max-width" | "max-height"
            ))
}

/// 控件档位与 BorderBeam 渐变方块边长由所属解析器消费，不作为外部布局尺寸剥离。
/// 非法枚举、长度或预算在作者候选应用前由同一注册表拒绝。
pub fn bypass_attribute_for(tag: &str, key: &str) -> bool {
    bypass_attribute(key) && !control_size_field(tag, key)
}
pub fn bypass_attribute(key: &str) -> bool {
    layout_bypass(key)
        || matches!(
            key.trim().to_ascii_lowercase().as_str(),
            "id" | "name" | "tag" | "text" | "visible" | "style"
        )
}

/// Public Slot contracts use the actual EUI container descriptors in both author
/// and runtime preparation. Behavior binding and resource authority stay outside.
pub fn validate_public_slots<R>(
    nodes: &BTreeMap<UiNodeId, UiLayoutNode<R>>,
    public_slots: &BTreeMap<cell_ui::UiPublicSlotId, cell_ui::UiPublicSlot>,
    registry: &WidgetFactoryRegistry,
) -> Result<(), LayoutError> {
    use cell_ui::{UiSlotCardinality, UiSlotLayout};
    cell_ui::validation::validate_public_slot_shapes(nodes, public_slots)
        .map_err(|e| error(e.field, e.reason))?;
    for slot in public_slots.values() {
        let target = &nodes[&slot.target];
        let desc = registry
            .descriptor(&target.tag)
            .ok_or_else(|| error("public_slots", "unknown slot container"))?;
        let layout = registry
            .layout_descriptor(&target.tag)
            .ok_or_else(|| error("public_slots", "missing slot layout"))?;
        let expected = match layout.child_slot {
            SlotParentKind::Anchor => UiSlotLayout::Anchor,
            SlotParentKind::Overlay => UiSlotLayout::Overlay,
            SlotParentKind::HorizontalLinear | SlotParentKind::VerticalLinear => {
                UiSlotLayout::Linear
            }
            SlotParentKind::Grid => UiSlotLayout::Grid,
            SlotParentKind::Dock => UiSlotLayout::Dock,
            SlotParentKind::Wrap => UiSlotLayout::Wrap,
            SlotParentKind::Canvas => UiSlotLayout::Canvas,
            SlotParentKind::None => UiSlotLayout::Content,
            SlotParentKind::Unsupported => {
                return Err(error("public_slots", "unsupported container layout"));
            }
        };
        if slot.layout != expected {
            return Err(error(
                "public_slots",
                "declared slot layout differs from actual container contract",
            ));
        }
        match slot.cardinality {
            UiSlotCardinality::Single => {
                if desc.child_policy != WidgetChildPolicy::Single
                    || target.children.len() != 1
                    || slot.layout != UiSlotLayout::Content
                {
                    return Err(error(
                        "public_slots",
                        "single slot requires a real single-content container with its default child",
                    ));
                }
                let child = nodes
                    .get(&target.children[0].child)
                    .ok_or_else(|| error("public_slots", "default content node missing"))?;
                if child.resource_instance.is_some()
                    || !matches!(child.tag.as_str(), "AnchorPanel" | "OverlayPanel")
                    || !child.children.is_empty()
                    || !child.text.is_empty()
                    || !child.attributes.is_empty()
                {
                    return Err(error(
                        "public_slots",
                        "single-slot default content must be an empty panel",
                    ));
                }
            }
            UiSlotCardinality::Multiple => {
                if !matches!(
                    desc.child_policy,
                    WidgetChildPolicy::Multiple | WidgetChildPolicy::KeyedMultiple
                ) {
                    return Err(error(
                        "public_slots",
                        "multiple slot requires a real multi-child container",
                    ));
                }
            }
        }
    }
    Ok(())
}


#[cfg(test)]
mod tests;
