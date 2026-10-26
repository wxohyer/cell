//! Shared lowering and EUI semantic validation over neutral UI trees.
use crate::{EuiSlot, EuiSlotExt};
use cell_ui::{LayoutBudget, StoredSlot, UiLayoutNode, UiNodeId, UiResourceMountPlan};
use eui::declarative::{
    LayoutChildTopology, SlotParentKind, SourceElementKey, StyleSheet, UiDocument, UiElement,
    WidgetChildPolicy, WidgetFactoryRegistry, WidgetLayoutCapability,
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
        for (id, node) in self.nodes {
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
            let descriptor = registry.descriptor(render_tag).ok_or_else(|| {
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
                WidgetChildPolicy::None if !node.children.is_empty() => {
                    return Err(error("node.children", "leaf cannot have children"));
                }
                WidgetChildPolicy::Single if node.children.len() != 1 => {
                    return Err(error("node.children", "exactly one child required"));
                }
                WidgetChildPolicy::OptionalSingle if node.children.len() > 1 => {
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
            for link in &node.children {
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
                    link.slot.validate()?;
                } else {
                    if link.public_slot.is_some() {
                        return Err(error(
                            "public_slot",
                            "only resource-instance caller edges name foreign public slots",
                        ));
                    }
                    validate_slot_parent(
                        registry,
                        &node.tag,
                        if self.nodes[&link.child].resource_instance.is_some() {
                            "OverlayPanel"
                        } else {
                            &self.nodes[&link.child].tag
                        },
                        link.slot,
                    )?;
                }
            }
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
            let mut attributes = node.attributes.clone();
            attributes.insert("id".into(), node.name.clone());
            if !node.text.is_empty() {
                attributes.insert("text".into(), node.text.clone());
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
                        UiElement {
                            source_key: Some(SourceElementKey::new(
                                2 * self.nodes.len() as u64 + keys[&link.child].value(),
                            )),
                            tag: region.tag().into(),
                            attributes: link.slot.dock_region_attributes(),
                            children: vec![element],
                            text: String::new(),
                        }
                    } else {
                        element
                    }
                })
                .collect();
            let element = UiElement {
                source_key: Some(keys[&id]),
                tag: if node.resource_instance.is_some() {
                    "OverlayPanel".into()
                } else {
                    node.tag.clone()
                },
                attributes,
                children,
                text: node.text.clone(),
            };
            // The source and author CSS identity belong to the real widget. The
            // generated wrapper receives the parent edge Slot on the next pass.
            let element = if node.visible {
                element
            } else {
                UiElement {
                    source_key: Some(SourceElementKey::new(
                        self.nodes.len() as u64 + keys[&id].value(),
                    )),
                    tag: "Visibility".into(),
                    attributes: BTreeMap::from([("state".into(), "hidden".into())]),
                    children: vec![element],
                    text: String::new(),
                }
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
        .descriptor(parent_tag)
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
