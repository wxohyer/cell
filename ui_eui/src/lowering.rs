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
        | (SlotParentKind::Overlay, EuiSlot::Overlay(_)) => true,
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
            "slot kind or main-axis growth does not match parent contract",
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
    matches!(
        tag,
        "TextInput" | "TimePicker" | "Switch" | "ProgressBar" | "BorderBeam"
    ) && key == "size"
}

#[cfg(test)]
mod switch_author_tests {
    use super::*;

    fn validate(attributes: &[(&str, &str)], stylesheet: &str) -> Result<(), LayoutError> {
        let mut node: UiLayoutNode<String> = UiLayoutNode::new("Switch");
        node.attributes = attributes
            .iter()
            .map(|(key, value)| ((*key).into(), (*value).into()))
            .collect();
        let root = node.id;
        let nodes = BTreeMap::from([(root, node)]);
        UiTree {
            root,
            nodes: &nodes,
            title: "Switch",
            stylesheet,
        }
        .validate(&crate::author_registry(), LayoutBudget::default())
    }

    #[test]
    fn switch_enum_size_and_bounded_state_content_are_pure_author_properties() {
        assert!(!bypass_attribute_for("Switch", "size"));
        for tag in ["Label", "Frame", "SizeBox", "Unknown"] {
            assert!(bypass_attribute_for(tag, "size"));
        }
        for value in ["small", "medium", "default"] {
            assert!(validate(&[("size", value)], "").is_ok());
            assert!(validate(&[], &format!("Switch {{ size: {value}; }}")).is_ok());
        }
        assert!(validate(&[("size", "42 24")], "").is_err());
        assert!(validate(&[], "Switch { size: 42 24; }").is_err());
        assert!(validate(&[], "Switch { size: small; checked-text: 开; unchecked-text: 关; loading: true; read-only: true; checked-icon: cell/actions/save; unchecked-icon: none; color: token(color.text); }").is_ok());
        for (key, value) in [
            ("loading", "yes"),
            ("read-only", "1"),
            ("checked-icon", "bad key"),
            ("disabled-opacity", "2"),
            ("content-gap", "-1"),
            ("width", "44"),
        ] {
            assert!(validate(&[(key, value)], "").is_err(), "{key}={value}");
        }
        for key in ["checked-text", "unchecked-text", "semantics-label"] {
            assert!(validate(&[(key, &"中".repeat(342))], "").is_err());
        }
    }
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
mod text_input_tests {
    use super::*;

    fn validate(attributes: &[(&str, &str)], stylesheet: &str) -> Result<(), LayoutError> {
        let mut node: UiLayoutNode<String> = UiLayoutNode::new("TextInput");
        node.attributes = attributes
            .iter()
            .map(|(name, value)| ((*name).into(), (*value).into()))
            .collect();
        let root = node.id;
        let nodes = BTreeMap::from([(root, node)]);
        UiTree {
            root,
            nodes: &nodes,
            title: "TextInput",
            stylesheet,
        }
        .validate(&crate::author_registry(), LayoutBudget::default())
    }

    #[test]
    fn only_text_input_size_enum_is_exempt_from_external_geometry_bypass() {
        assert!(!bypass_attribute_for("TextInput", "size"));
        for tag in ["Button", "Label", "Frame", "SizeBox", "Unknown"] {
            assert!(bypass_attribute_for(tag, "size"), "{tag}");
        }
        for key in ["width", "height", "slot-width", "bounds", "Size"] {
            assert!(bypass_attribute_for("TextInput", key), "{key}");
        }
        assert!(validate(&[], "TextInput { size: large; }").is_ok());
        assert!(validate(&[], "TextInput { size: 100 20; }").is_err());
    }

    #[test]
    fn neutral_author_text_input_uses_runtime_functional_and_style_parsers() {
        assert!(
            validate(
                &[
                    ("size", "small"),
                    ("variant", "underlined"),
                    ("count-mode", "graphemes"),
                    ("max-length", "0"),
                    ("show-count", "true")
                ],
                ""
            )
            .is_ok()
        );
        for (name, value) in [
            ("size", "huge"),
            ("variant", "flat"),
            ("status", "success"),
            ("allow-clear", "yes"),
            ("password-reveal", "1"),
            ("max-length", "-1"),
            ("count-max", "1.5"),
            ("size", "100 20"),
        ] {
            assert!(
                validate(&[(name, value)], "").is_err(),
                "author accepted {name}={value}"
            );
        }
        assert!(
            validate(
                &[("background", "token(color.field)"), ("font-size", "14")],
                ""
            )
            .is_ok()
        );
        for css in [
            "TextInput { size: huge; }",
            "TextInput { variant: flat; }",
            "TextInput { padding: -1; }",
            "TextInput { font-size: NaN; }",
        ] {
            assert!(validate(&[], css).is_err(), "author accepted {css}");
        }
    }
}

#[cfg(all(test, feature = "time-picker"))]
mod time_picker_tests {
    use super::*;
    fn validate(attributes: &[(&str, &str)], stylesheet: &str) -> Result<(), LayoutError> {
        let mut node: UiLayoutNode<String> = UiLayoutNode::new("TimePicker");
        node.attributes = attributes
            .iter()
            .map(|(k, v)| ((*k).into(), (*v).into()))
            .collect();
        let root = node.id;
        let nodes = BTreeMap::from([(root, node)]);
        UiTree {
            root,
            nodes: &nodes,
            title: "TimePicker",
            stylesheet,
        }
        .validate(&crate::author_registry(), LayoutBudget::default())
    }
    #[test]
    fn time_picker_author_shares_legacy_format_value_and_ambiguity_validation() {
        for (format, value) in [("HH.mm.ss", "13.30.56"), ("HH时mm分ss秒", "13时30分56秒")] {
            let result = validate(&[("format", format), ("value", value)], "");
            assert!(result.is_ok(), "{format}: {result:?}");
        }
        for format in ["Hmm", "mss"] {
            assert!(validate(&[("format", format)], "").is_err(), "{format}");
        }
        assert!(validate(&[("format", "HH.mm.ss"), ("value", "13.99.56")], "").is_err());
    }

    #[test]
    fn time_picker_author_uses_runtime_contract_without_geometry_bypass() {
        assert!(!bypass_attribute_for("TimePicker", "size"));
        let result = validate(
            &[
                ("value", "13:30:56"),
                ("format", "HH:mm"),
                ("size", "large"),
                ("variant", "filled"),
                ("status", "warning"),
                ("need-confirm", "true"),
                ("disabled-hours", "0,1,2"),
                ("placement", "top-right"),
            ],
            "",
        );
        assert!(result.is_ok(), "{result:?}");
        for (name, value) in [
            ("value", "1::2"),
            ("format", "bad"),
            ("size", "100 20"),
            ("variant", "flat"),
            ("status", "success"),
            ("need-confirm", "1"),
            ("input-read-only", "yes"),
            ("hour-step", "0"),
            ("minute-step", "61"),
            ("second-step", "1.5"),
            ("disabled-hours", "24"),
            ("disabled-seconds", "60"),
            ("placement", "left"),
            ("width", "220"),
            ("height", "40"),
        ] {
            assert!(validate(&[(name, value)], "").is_err(), "{name}={value}");
        }
        for css in [
            "TimePicker { size: huge; }",
            "TimePicker { variant: flat; }",
            "TimePicker { row-height: -1; }",
            "TimePicker { font-size: NaN; }",
        ] {
            assert!(validate(&[], css).is_err(), "{css}");
        }
        let result = validate(
            &[("background", "token(color.field)")],
            "TimePicker { size: small; variant: underlined; }",
        );
        assert!(result.is_ok(), "{result:?}");
    }
}

#[cfg(test)]
mod splitter_author_boundary_tests {
    use super::*;

    #[test]
    fn splitter_exact_slot_does_not_open_unsupported_panel_region_author_topology() {
        let registry = crate::author_registry();
        let descriptor = registry.layout_descriptor("Splitter").unwrap();
        assert_eq!(descriptor.capability, WidgetLayoutCapability::Slot);
        assert_eq!(descriptor.child_slot, SlotParentKind::None);
        assert_eq!(
            descriptor.child_topology,
            LayoutChildTopology::SingleContentRegions(&["SplitterPanel"])
        );
        assert!(registry.descriptor("SplitterPanel").is_none());
        for attributes in [
            BTreeMap::new(),
            BTreeMap::from([
                ("orientation".into(), "vertical".into()),
                ("lazy".into(), "true".into()),
            ]),
        ] {
            let mut node: UiLayoutNode<String> = UiLayoutNode::new("Splitter");
            node.attributes = attributes;
            let root = node.id;
            let nodes = BTreeMap::from([(root, node)]);
            let rejected = UiTree {
                root,
                nodes: &nodes,
                title: "Splitter boundary",
                stylesheet: "",
            }
            .validate(&registry, LayoutBudget::default())
            .unwrap_err();
            assert_eq!(rejected.field, "node.children");
            assert!(rejected.reason.contains("data/region topology"));
        }
    }
}

#[cfg(test)]
mod segmented_author_boundary_tests {
    use super::*;

    #[test]
    fn segmented_exact_slot_does_not_open_unsupported_author_data_topology() {
        let registry = crate::author_registry();
        let descriptor = registry.layout_descriptor("SegmentedControl").unwrap();
        assert_eq!(descriptor.capability, WidgetLayoutCapability::Slot);
        assert_eq!(descriptor.child_topology, LayoutChildTopology::Data);
        assert!(bypass_attribute_for("SegmentedControl", "size"));
        for attributes in [
            BTreeMap::new(),
            BTreeMap::from([
                ("block".into(), "true".into()),
                ("orientation".into(), "vertical".into()),
            ]),
        ] {
            let mut node: UiLayoutNode<String> = UiLayoutNode::new("SegmentedControl");
            node.attributes = attributes;
            let root = node.id;
            let nodes = BTreeMap::from([(root, node)]);
            let rejected = UiTree {
                root,
                nodes: &nodes,
                title: "Segmented boundary",
                stylesheet: "",
            }
            .validate(&registry, LayoutBudget::default())
            .unwrap_err();
            assert_eq!(rejected.field, "node.children");
            assert!(rejected.reason.contains("data/region topology"));
        }
    }
}

#[cfg(test)]
mod local_authoring_tests {
    use super::*;
    use cell_ui::{ChildLink, StoredLength};

    fn valid_full(
        nodes: &BTreeMap<UiNodeId, UiLayoutNode<()>>,
        root: UiNodeId,
        css: &str,
        registry: &WidgetFactoryRegistry,
    ) -> bool {
        let tree = UiTree {
            root,
            nodes,
            title: "",
            stylesheet: css,
        };
        tree.parts(registry, LayoutBudget::default())
            .is_ok_and(|parts| {
                let sheet = StyleSheet::parse(css).unwrap();
                parts
                    .into_iter()
                    .all(|part| part.document.validate_authoring(&sheet, registry).is_ok())
            })
    }

    #[test]
    fn local_actual_grid_edge_and_token_binding_agree_with_full() {
        crate::with_author_registry(|registry| {
            let mut parent = UiLayoutNode::<()>::new("GridPanel");
            let mut child = UiLayoutNode::<()>::new("Label");
            let mut slot = StoredSlot::grid(0, 0);
            if let StoredSlot::Grid { ref mut item, .. } = slot {
                item.width = StoredLength::Percent(0.5);
            }
            let edge = ChildLink {
                child: child.id,
                public_slot: None,
                slot,
            };
            parent.children.push(edge);
            for (cell, visible, css, accepted) in [
                (
                    Some("50 50"),
                    true,
                    "Label { color: token(color.text); }",
                    true,
                ),
                (
                    Some("50 50"),
                    false,
                    "Visibility { mystery: token(color.text); }",
                    false,
                ),
                (None, true, "", false),
                (
                    Some("50 50"),
                    true,
                    "Label { mystery: token(color.text); }",
                    false,
                ),
                (
                    Some("50 50"),
                    true,
                    "Label { color: token(unknown); }",
                    false,
                ),
            ] {
                parent.attributes.clear();
                if let Some(value) = cell {
                    parent.attributes.insert("cell-size".into(), value.into());
                }
                child.visible = visible;
                let sheet = StyleSheet::parse(css).unwrap();
                let nodes =
                    BTreeMap::from([(parent.id, parent.clone()), (child.id, child.clone())]);
                let parent_ok = validate_local_authoring_links(
                    &parent,
                    1,
                    &[edge],
                    None,
                    &sheet,
                    registry,
                    |id| nodes.get(&id),
                );
                let child_ok =
                    validate_local_authoring(&child, Some(slot), &sheet, registry, |id| {
                        nodes.get(&id)
                    });
                assert_eq!(
                    parent_ok.unwrap_or(false) && child_ok.unwrap_or(false),
                    accepted,
                    "{css}, {cell:?}"
                );
                assert_eq!(
                    valid_full(&nodes, parent.id, css, registry),
                    accepted,
                    "{css}, {cell:?}"
                );
            }
        });
    }

    #[test]
    fn changed_edges_do_not_touch_frozen_siblings_or_fetch_grandchildren() {
        let parent = UiLayoutNode::<()>::new("OverlayPanel");
        let mut child = UiLayoutNode::<()>::new("ScrollView");
        let slot = StoredSlot::from_eui(eui::layout::OverlaySlot::default());
        child.children.push(ChildLink {
            child: parent.id,
            public_slot: None,
            slot: StoredSlot::Content {},
        });
        let edge = ChildLink {
            child: child.id,
            public_slot: None,
            slot,
        };
        let result = crate::with_author_registry(|registry| {
            validate_local_authoring_links(
                &parent,
                700,
                &[edge],
                None,
                &StyleSheet::default(),
                registry,
                |id| {
                    assert_eq!(id, child.id);
                    Some(&child)
                },
            )
        });
        assert!(result.unwrap());
        let shape = crate::slot::authoring_slot_shape(slot);
        let fields = slot.to_attributes();
        assert_eq!(shape.attributes, fields.len() as u64);
        assert_eq!(
            shape.text_bytes,
            fields
                .iter()
                .map(|(k, v)| (k.len() + v.len()) as u64)
                .sum::<u64>()
        );
    }
}
