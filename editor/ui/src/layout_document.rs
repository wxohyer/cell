//! Schema-3 author layout graph. Ordered parent edges are the only layout source.
//!
//! This module does not migrate schema 2, calculate widget geometry, publish project
//! transactions, or replace the legacy adapter. Hosts supply the authoritative EUI registry.

mod composition;
#[cfg(test)]
mod content_tests;
mod fragment;
#[cfg(test)]
mod remaining_tests;
mod slot;
pub use fragment::LayoutFragment;
pub use slot::{
    EuiSlot, StoredAlign, StoredAnchorAxis, StoredDockRegion, StoredDockSize, StoredItemLayout,
    StoredLength, StoredSlot,
};

use crate::resource_instance::*;
use crate::{UiNodeId, UiPublicSlotId};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use eui::declarative::{
    LayoutChildTopology, SlotParentKind, SourceElementKey, StyleSheet, UiDocument, UiElement,
    WidgetChildPolicy, WidgetFactoryRegistry, WidgetLayoutCapability,
};
use eui::layout::{AnchorSlot, LayoutError, LayoutLength, LinearSlot, OverlaySlot};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const LAYOUT_DOCUMENT_SCHEMA_VERSION: u32 = 3;
pub const BEHAVIOR_DOCUMENT_SCHEMA_VERSION: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LayoutBudget {
    pub max_bytes: usize,
    pub max_nodes: usize,
    pub max_depth: usize,
    pub max_text_bytes: usize,
    pub max_attributes_per_node: usize,
}
impl Default for LayoutBudget {
    fn default() -> Self {
        Self {
            max_bytes: 8 * 1024 * 1024,
            max_nodes: 10_000,
            max_depth: 128,
            max_text_bytes: 4 * 1024 * 1024,
            max_attributes_per_node: 128,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChildLink {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_slot: Option<UiPublicSlotId>,
    pub child: UiNodeId,
    pub slot: StoredSlot,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UiLayoutNode {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_instance: Option<UiResourceInstance>,
    pub id: UiNodeId,
    pub tag: String,
    pub name: String,
    pub text: String,
    pub visible: bool,
    #[serde(deserialize_with = "unique_attributes")]
    pub attributes: BTreeMap<String, String>,
    pub children: Vec<ChildLink>,
}
impl UiLayoutNode {
    pub fn new(tag: impl Into<String>) -> Self {
        let id = SystemIdGenerator.generate();
        let tag = tag.into();
        Self {
            id,
            resource_instance: None,
            name: format!("{}-{id}", tag.to_ascii_lowercase()),
            tag,
            text: String::new(),
            visible: true,
            attributes: BTreeMap::new(),
            children: Vec::new(),
        }
    }
}

/// No cached parent map or node position/size is serialized. Root size comes from the host.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutDocument {
    pub attachment: Option<
        blueprint_definition::BehaviorAttachment<
            crate::behavior::UiBehaviorResource,
            crate::behavior::UiBehaviorTarget,
        >,
    >,
    pub public_slots: BTreeMap<UiPublicSlotId, UiPublicSlot>,
    pub schema_version: u32,
    pub behavior: Option<crate::behavior::UiEmbeddedBehavior>,
    pub title: String,
    pub root: UiNodeId,
    pub nodes: BTreeMap<UiNodeId, UiLayoutNode>,
    pub stylesheet: String,
}

/// Derived lookup tables for a validated layout document.
///
/// The authoring schema keeps ordered child links as the only persisted topology. This
/// index is deliberately transient: it is rebuilt from an accepted root and never becomes
/// a second source of truth. Callers that need several parent/slot lookups should build it
/// once instead of scanning every node for each lookup.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LayoutIndex {
    parents: BTreeMap<UiNodeId, UiNodeId>,
    slots: BTreeMap<UiNodeId, StoredSlot>,
    positions: BTreeMap<UiNodeId, usize>,
}

impl LayoutIndex {
    pub fn parent_of(&self, child: UiNodeId) -> Option<UiNodeId> {
        self.parents.get(&child).copied()
    }

    pub fn layout(&self, child: UiNodeId) -> Option<&StoredSlot> {
        self.slots.get(&child)
    }

    pub fn position(&self, child: UiNodeId) -> Option<usize> {
        self.positions.get(&child).copied()
    }

    pub fn len(&self) -> usize {
        self.parents.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parents.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReparentLayout {
    /// Preserve the typed value only when accepted by the destination parent.
    Preserve,
    /// Use the destination parent's default Slot, explicitly discarding old placement.
    Reset,
    /// A caller-provided semantic value. This does not assert a keep-rectangle conversion.
    Explicit(StoredSlot),
}
#[derive(Clone, Debug, PartialEq)]
pub struct ClonedLayoutSubtree {
    pub root: UiNodeId,
    pub identities: BTreeMap<UiNodeId, UiNodeId>,
}

/// Pure build IR and a separate source-to-author identity map. Name/id/class remain author values.
/// Generic `visible` lowering still requires a host/builder visibility adapter.
#[derive(Clone, Debug, PartialEq)]
pub struct LoweredLayoutDocument {
    pub resource_mounts: Vec<UiResourceMountPlan>,
    pub document: UiDocument,
    pub sources: BTreeMap<SourceElementKey, UiNodeId>,
}

impl LayoutDocument {
    pub fn new(title: impl Into<String>, root: UiLayoutNode) -> Self {
        Self {
            schema_version: LAYOUT_DOCUMENT_SCHEMA_VERSION,
            behavior: None,
            attachment: None,
            public_slots: BTreeMap::new(),
            title: title.into(),
            root: root.id,
            nodes: BTreeMap::from([(root.id, root)]),
            stylesheet: String::new(),
        }
    }
    /// New behavior-capable author format; upgrading an existing image remains explicit.
    pub fn new_behavior_document(title: impl Into<String>, root: UiLayoutNode) -> Self {
        let mut document = Self::new(title, root);
        document.schema_version = BEHAVIOR_DOCUMENT_SCHEMA_VERSION;
        document
    }

    pub fn new_resource_document(title: impl Into<String>, root: UiLayoutNode) -> Self {
        let mut document = Self::new(title, root);
        document.schema_version = RESOURCE_DOCUMENT_SCHEMA_VERSION;
        document
    }

    pub fn node(&self, id: UiNodeId) -> Option<&UiLayoutNode> {
        self.nodes.get(&id)
    }

    /// Builds transient parent, Slot, and ordered-child indexes from the document.
    ///
    /// This performs only topology indexing. Full schema, widget, and layout validation
    /// remains the responsibility of `validate_tree`; callers should build this index only
    /// after that validation succeeds (or handle the explicit malformed-topology errors).
    pub fn build_index(&self) -> Result<LayoutIndex, LayoutError> {
        let mut index = LayoutIndex::default();
        for (parent, node) in &self.nodes {
            for (position, link) in node.children.iter().enumerate() {
                if !self.nodes.contains_key(&link.child) {
                    return Err(error("children", "child identity does not exist"));
                }
                if index.parents.insert(link.child, *parent).is_some() {
                    return Err(error("children", "child has multiple incoming edges"));
                }
                index.slots.insert(link.child, link.slot);
                index.positions.insert(link.child, position);
            }
        }
        Ok(index)
    }

    pub fn parent_of(&self, child: UiNodeId) -> Option<UiNodeId> {
        self.nodes
            .values()
            .find(|node| node.children.iter().any(|link| link.child == child))
            .map(|node| node.id)
    }
    pub fn layout(&self, child: UiNodeId) -> Option<&StoredSlot> {
        self.nodes
            .values()
            .flat_map(|node| &node.children)
            .find(|link| link.child == child)
            .map(|link| &link.slot)
    }
    pub fn validate_tree(
        &self,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<(), LayoutError> {
        if !matches!(
            self.schema_version,
            LAYOUT_DOCUMENT_SCHEMA_VERSION
                | BEHAVIOR_DOCUMENT_SCHEMA_VERSION
                | RESOURCE_DOCUMENT_SCHEMA_VERSION
        ) {
            return Err(error(
                "schema_version",
                "UI layout accepts schema 3, 4 or 5 only",
            ));
        }
        if self.schema_version != BEHAVIOR_DOCUMENT_SCHEMA_VERSION && self.behavior.is_some() {
            return Err(error(
                "behavior",
                "embedded behavior requires explicit schema-4 migration",
            ));
        }
        if self.schema_version != RESOURCE_DOCUMENT_SCHEMA_VERSION
            && (self.attachment.is_some()
                || !self.public_slots.is_empty()
                || self.nodes.values().any(|n| {
                    n.resource_instance.is_some()
                        || n.children.iter().any(|l| l.public_slot.is_some())
                }))
        {
            return Err(error(
                "composition",
                "resource composition requires explicit schema-5 migration",
            ));
        }
        self.validate_composition(registry)?;
        if self.nodes.is_empty() || self.nodes.len() > budget.max_nodes {
            return Err(error("nodes", "node budget exceeded or empty graph"));
        }
        if !self.nodes.contains_key(&self.root) {
            return Err(error("root", "root does not exist"));
        }
        let mut text_bytes = self
            .title
            .len()
            .checked_add(self.stylesheet.len())
            .ok_or_else(|| error("text", "text budget overflow"))?;
        if text_bytes > budget.max_text_bytes {
            return Err(error("text", "text budget exceeded"));
        }
        let styles =
            StyleSheet::parse(&self.stylesheet).map_err(|e| error("stylesheet", e.to_string()))?;
        let mut parents = BTreeMap::new();
        let mut names = BTreeSet::new();
        let mut edge_count = 0usize;
        for (id, node) in &self.nodes {
            if *id != node.id {
                return Err(error("node.id", "map key differs from node identity"));
            }
            if node.name.is_empty() || !names.insert(node.name.as_str()) {
                return Err(error(
                    "node.name",
                    "author names must be nonempty and unique",
                ));
            }
            if node.attributes.len() > budget.max_attributes_per_node {
                return Err(error("attributes", "attribute budget exceeded"));
            }
            for length in [node.tag.len(), node.name.len(), node.text.len()]
                .into_iter()
                .chain(
                    node.attributes
                        .iter()
                        .flat_map(|(key, value)| [key.len(), value.len()]),
                )
            {
                text_bytes = text_bytes
                    .checked_add(length)
                    .ok_or_else(|| error("text", "text budget overflow"))?;
                if text_bytes > budget.max_text_bytes {
                    return Err(error("text", "text budget exceeded"));
                }
            }
            for key in node.attributes.keys() {
                if bypass_attribute(key) {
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
            let descriptor = registry
                .descriptor(render_tag)
                .ok_or_else(|| error("node.tag", format!("unknown widget {}", node.tag)))?;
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
                    "data/region topology is not representable by schema-3 widget links",
                ));
            }
            // Layout metadata does not validate arbitrary custom properties. Fail closed until
            // the registry exposes a pure custom-property schema validator to the author codec.
            if !descriptor.builtin {
                return Err(error(
                    "node.tag",
                    "custom author property validation is not yet supported",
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
            let resolved = styles
                .resolve(&element)
                .map_err(|e| error("stylesheet", e.to_string()))?;
            if let Some(key) = resolved.properties().keys().find(|key| layout_bypass(key)) {
                return Err(error(
                    format!("stylesheet.{key}"),
                    "effective external layout must be stored on the parent link",
                ));
            }
            edge_count = edge_count
                .checked_add(node.children.len())
                .ok_or_else(|| error("children", "edge budget overflow"))?;
            if edge_count >= self.nodes.len() {
                return Err(error("children", "too many edges for a single rooted tree"));
            }
            let mut regions = BTreeSet::new();
            let mut cells = BTreeSet::new();
            if node.tag == "UniformGridPanel" {
                if node
                    .attributes
                    .get("columns")
                    .is_some_and(|raw| raw.parse::<u32>().map_or(true, |n| n == 0 || n > 65536))
                {
                    return Err(error("columns", "UniformGrid columns must be 1..=65536"));
                }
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
                if link.child == self.root {
                    return Err(error("root", "root cannot have an incoming slot"));
                }
                if !self.nodes.contains_key(&link.child) {
                    return Err(error("children", "child identity does not exist"));
                }
                if parents.insert(link.child, *id).is_some() {
                    return Err(error("children", "child has multiple incoming edges"));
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
                    self.validate_slot_parent(*id, link.child, link.slot, registry)?;
                }
            }
        }
        if edge_count != self.nodes.len() - 1 {
            return Err(error("children", "orphan nodes are not allowed"));
        }
        let mut visited = BTreeSet::new();
        let mut pending = vec![(self.root, 0usize)];
        while let Some((id, depth)) = pending.pop() {
            if depth > budget.max_depth {
                return Err(error("children", "tree depth budget exceeded"));
            }
            if !visited.insert(id) {
                return Err(error("children", "cycle detected"));
            }
            for link in self.nodes[&id].children.iter().rev() {
                pending.push((link.child, depth + 1));
            }
        }
        if visited.len() != self.nodes.len() {
            return Err(error("children", "unreachable cycle or orphan"));
        }
        let lowered = self.lower_unchecked();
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
        if let Some(behavior) = &self.behavior {
            if blueprint_editor::required_behavior_epoch(&behavior.definition) >= 12 {
                return Err(error(
                    "behavior",
                    "NeedsMigration: a main event graph requires the schema-5 attachment codec",
                ));
            }
            blueprint_editor::behavior::validate_behavior_content(
                behavior,
                &crate::behavior::UiBehaviorHost {
                    asset: None,
                    document: self,
                },
            )
            .map_err(|problem| error("behavior", problem.to_string()))?;
        }
        if let Some(attachment) = &self.attachment {
            blueprint_definition::validate_unresolved_attachment(attachment, Default::default())
                .map_err(|e| error("attachment", e.to_string()))?;
            if let Some(definition) = attachment.source.inline_definition() {
                blueprint_editor::behavior::validate_behavior_parts(
                    definition,
                    &attachment.slot,
                    &crate::behavior::UiBehaviorHost {
                        asset: None,
                        document: self,
                    },
                )
                .map_err(|e| error("attachment", e.to_string()))?;
            } else {
                // Foreign symbols are validated against the exact authorized source by relations.
                for target in attachment.slot.targets.values() {
                    use blueprint_editor::behavior::BehaviorHost;
                    crate::behavior::UiBehaviorHost {
                        asset: None,
                        document: self,
                    }
                    .validate_local(target)
                    .map_err(|e| error("attachment", e.to_string()))?;
                }
            }
        }
        Ok(())
    }
    pub fn validate_slot_parent(
        &self,
        parent: UiNodeId,
        child: UiNodeId,
        slot: StoredSlot,
        registry: &WidgetFactoryRegistry,
    ) -> Result<(), LayoutError> {
        let parent = self
            .nodes
            .get(&parent)
            .ok_or_else(|| error("parent", "parent does not exist"))?;
        let child = self
            .nodes
            .get(&child)
            .ok_or_else(|| error("child", "child does not exist"))?;
        validate_slot_parent(
            registry,
            &parent.tag,
            if child.resource_instance.is_some() {
                "OverlayPanel"
            } else {
                &child.tag
            },
            slot,
        )
    }
    fn change<R>(
        &mut self,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
        edit: impl FnOnce(&mut Self) -> Result<R, LayoutError>,
    ) -> Result<R, LayoutError> {
        self.validate_tree(registry, budget)?;
        let mut candidate = self.clone();
        let result = edit(&mut candidate)?;
        candidate.validate_tree(registry, budget)?;
        *self = candidate;
        Ok(result)
    }
    pub fn set_layout(
        &mut self,
        child: UiNodeId,
        slot: StoredSlot,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<(), LayoutError> {
        self.change(registry, budget, |doc| {
            let parent = doc
                .parent_of(child)
                .ok_or_else(|| error("child", "root or missing node has no incoming slot"))?;
            doc.nodes
                .get_mut(&parent)
                .unwrap()
                .children
                .iter_mut()
                .find(|link| link.child == child)
                .unwrap()
                .slot = slot;
            Ok(())
        })
    }
    /// Apply a complete selection edit with one clone and one final validation.
    pub fn set_layouts(
        &mut self,
        edits: Vec<(UiNodeId, StoredSlot)>,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<(), LayoutError> {
        self.change(registry, budget, |doc| {
            let mut edits: std::collections::BTreeMap<_, _> = {
                let mut values = std::collections::BTreeMap::new();
                for (id, slot) in edits {
                    if values.insert(id, slot).is_some() {
                        return Err(error("edits", "duplicate target"));
                    }
                }
                values
            };
            if edits.is_empty() {
                return Err(error("edits", "empty selection"));
            }
            for node in doc.nodes.values_mut() {
                for link in &mut node.children {
                    if let Some(slot) = edits.remove(&link.child) {
                        link.slot = slot;
                    }
                }
            }
            if !edits.is_empty() {
                return Err(error("edits", "root or missing target"));
            }
            Ok(())
        })
    }
    /// Retire only the mapping into deleted author objects. Declarations, nodes,
    /// handlers, pins and edges retain identity for rebinding and Project Undo.
    fn retire_deleted_behavior_targets(&mut self, removed: &std::collections::BTreeSet<UiNodeId>) {
        if let Some(behavior) = &mut self.behavior {
            behavior
                .slot
                .targets
                .retain(|_, target| !removed.contains(&target.node()));
        }
        if let Some(attachment) = &mut self.attachment {
            attachment
                .slot
                .targets
                .retain(|_, target| !removed.contains(&target.node()));
        }
    }
    /// Delete selected subtrees in one transaction, including overlapping selections.
    pub fn delete_subtrees(
        &mut self,
        children: Vec<UiNodeId>,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<(), LayoutError> {
        self.change(registry, budget, |doc| {
            if children.is_empty()
                || children
                    .iter()
                    .any(|id| *id == doc.root || !doc.nodes.contains_key(id))
            {
                return Err(error("children", "empty selection, root or missing target"));
            }
            let mut removed = std::collections::BTreeSet::new();
            let mut pending = children;
            while let Some(id) = pending.pop() {
                if removed.insert(id) {
                    pending.extend(doc.nodes[&id].children.iter().map(|link| link.child));
                }
            }
            doc.retire_deleted_behavior_targets(&removed);
            doc.nodes.retain(|id, _| !removed.contains(id));
            for node in doc.nodes.values_mut() {
                node.children.retain(|link| !removed.contains(&link.child));
            }
            Ok(())
        })
    }
    pub fn add_node(
        &mut self,
        parent: UiNodeId,
        index: usize,
        node: UiLayoutNode,
        slot: StoredSlot,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<UiNodeId, LayoutError> {
        self.change(registry, budget, move |doc| {
            if doc.nodes.contains_key(&node.id) || !node.children.is_empty() {
                return Err(error("node", "add requires a fresh leaf identity"));
            }
            let target = doc
                .nodes
                .get_mut(&parent)
                .ok_or_else(|| error("parent", "parent does not exist"))?;
            if index > target.children.len() {
                return Err(error("index", "insertion index exceeds child count"));
            }
            let id = node.id;
            target.children.insert(
                index,
                ChildLink {
                    public_slot: None,
                    child: id,
                    slot,
                },
            );
            doc.nodes.insert(id, node);
            Ok(id)
        })
    }
    /// Atomically insert a Single-content container and its empty author content panel.
    /// No invalid empty container is ever installed in the document.
    pub fn add_node_with_content(
        &mut self,
        parent: UiNodeId,
        index: usize,
        mut node: UiLayoutNode,
        content: UiLayoutNode,
        slot: StoredSlot,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<UiNodeId, LayoutError> {
        self.change(registry, budget, move |doc| {
            if registry.descriptor(&node.tag).map(|d| d.child_policy)
                != Some(WidgetChildPolicy::Single)
                || registry.layout_descriptor(&node.tag).map(|d| d.child_slot)
                    != Some(SlotParentKind::None)
            {
                return Err(error(
                    "node",
                    "content creation requires a Single-content container",
                ));
            }
            if node.id == content.id
                || doc.nodes.contains_key(&node.id)
                || doc.nodes.contains_key(&content.id)
                || !node.children.is_empty()
                || !content.children.is_empty()
                || content.tag != "AnchorPanel"
            {
                return Err(error(
                    "node",
                    "container and AnchorPanel content require fresh empty identities",
                ));
            }
            let target = doc
                .nodes
                .get_mut(&parent)
                .ok_or_else(|| error("parent", "parent does not exist"))?;
            if index > target.children.len() {
                return Err(error("index", "insertion index exceeds child count"));
            }
            let id = node.id;
            target.children.insert(
                index,
                ChildLink {
                    public_slot: None,
                    child: id,
                    slot,
                },
            );
            node.children.push(ChildLink {
                public_slot: None,
                child: content.id,
                slot: StoredSlot::Content {},
            });
            doc.nodes.insert(content.id, content);
            doc.nodes.insert(id, node);
            Ok(id)
        })
    }
    /// Replace a content container's complete child subtree in one validated change.
    /// New identities must be fresh even when an old subtree will be removed.
    pub fn replace_content(
        &mut self,
        parent: UiNodeId,
        mut node: UiLayoutNode,
        content: Option<UiLayoutNode>,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<UiNodeId, LayoutError> {
        self.change(registry, budget, move |doc| {
            let target = doc
                .nodes
                .get(&parent)
                .ok_or_else(|| error("parent", "parent does not exist"))?;
            if !matches!(
                registry.descriptor(&target.tag).map(|d| d.child_policy),
                Some(WidgetChildPolicy::Single | WidgetChildPolicy::OptionalSingle)
            ) || registry
                .layout_descriptor(&target.tag)
                .map(|d| d.child_slot)
                != Some(SlotParentKind::None)
            {
                return Err(error("parent", "replacement requires a content container"));
            }
            if doc.nodes.contains_key(&node.id) || !node.children.is_empty() {
                return Err(error("node", "replacement requires a fresh empty identity"));
            }
            let single = registry.descriptor(&node.tag).map(|d| d.child_policy)
                == Some(WidgetChildPolicy::Single);
            if single != content.is_some() {
                return Err(error("node", "Single replacement requires author content"));
            }
            if let Some(content) = &content {
                if content.id == node.id
                    || doc.nodes.contains_key(&content.id)
                    || !content.children.is_empty()
                    || content.tag != "AnchorPanel"
                {
                    return Err(error(
                        "content",
                        "requires a fresh empty AnchorPanel identity",
                    ));
                }
            }
            let removed: Vec<_> = target
                .children
                .iter()
                .flat_map(|link| doc.subtree_ids(link.child))
                .collect();
            doc.retire_deleted_behavior_targets(&removed.iter().copied().collect());
            for id in removed {
                doc.nodes.remove(&id);
            }
            let id = node.id;
            if let Some(content) = content {
                node.children.push(ChildLink {
                    public_slot: None,
                    child: content.id,
                    slot: StoredSlot::Content {},
                });
                doc.nodes.insert(content.id, content);
            }
            doc.nodes.insert(id, node);
            doc.nodes.get_mut(&parent).unwrap().children = vec![ChildLink {
                public_slot: None,
                child: id,
                slot: StoredSlot::Content {},
            }];
            Ok(id)
        })
    }
    pub fn delete_subtree(
        &mut self,
        child: UiNodeId,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Vec<UiNodeId>, LayoutError> {
        self.change(registry, budget, |doc| {
            let parent = doc
                .parent_of(child)
                .ok_or_else(|| error("child", "cannot delete root or missing node"))?;
            let removed = doc.subtree_ids(child);
            doc.nodes
                .get_mut(&parent)
                .unwrap()
                .children
                .retain(|link| link.child != child);
            doc.retire_deleted_behavior_targets(&removed.iter().copied().collect());
            for id in &removed {
                doc.nodes.remove(id);
            }
            Ok(removed)
        })
    }
    /// Absolute final sibling index; all other siblings keep their relative order.
    pub fn reorder(
        &mut self,
        child: UiNodeId,
        index: usize,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<(), LayoutError> {
        self.change(registry, budget, |doc| {
            let parent = doc
                .parent_of(child)
                .ok_or_else(|| error("child", "root or missing node cannot be reordered"))?;
            let children = &mut doc.nodes.get_mut(&parent).unwrap().children;
            if index >= children.len() {
                return Err(error("index", "final sibling index out of bounds"));
            }
            let old = children
                .iter()
                .position(|link| link.child == child)
                .unwrap();
            let link = children.remove(old);
            children.insert(index, link);
            Ok(())
        })
    }
    pub fn reparent(
        &mut self,
        child: UiNodeId,
        parent: UiNodeId,
        index: usize,
        policy: ReparentLayout,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<(), LayoutError> {
        self.change(registry, budget, |doc| {
            let old_parent = doc
                .parent_of(child)
                .ok_or_else(|| error("child", "cannot reparent root or missing node"))?;
            if doc.subtree_ids(child).contains(&parent) {
                return Err(error("parent", "reparent would create a cycle"));
            }
            let slot =
                doc.destination_slot(parent, *doc.layout(child).unwrap(), policy, registry)?;
            let old = &mut doc.nodes.get_mut(&old_parent).unwrap().children;
            old.retain(|link| link.child != child);
            let target = &mut doc
                .nodes
                .get_mut(&parent)
                .ok_or_else(|| error("parent", "missing destination"))?
                .children;
            if index > target.len() {
                return Err(error("index", "insertion index out of bounds"));
            }
            target.insert(
                index,
                ChildLink {
                    public_slot: None,
                    child,
                    slot,
                },
            );
            Ok(())
        })
    }
    pub(crate) fn reject_bound_subtree_copy(
        &self,
        ids: &BTreeSet<UiNodeId>,
    ) -> Result<(), LayoutError> {
        if self.behavior.as_ref().is_some_and(|behavior| {
            behavior
                .slot
                .targets
                .values()
                .any(|target| ids.contains(&target.node()))
        }) || self
            .attachment
            .as_ref()
            .is_some_and(|a| a.slot.targets.values().any(|t| ids.contains(&t.node())))
        {
            return Err(error(
                "behavior.copy",
                "this subtree owns behavior bindings; copying its logical closure is not supported, use a complete resource copy",
            ));
        }
        Ok(())
    }

    pub fn clone_subtree(
        &mut self,
        source: UiNodeId,
        parent: UiNodeId,
        index: usize,
        policy: ReparentLayout,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<ClonedLayoutSubtree, LayoutError> {
        self.change(registry, budget, |doc| {
            if !doc.nodes.contains_key(&source) {
                return Err(error("source", "source does not exist"));
            }
            let ids = doc.subtree_ids(source);
            doc.reject_bound_subtree_copy(&ids.iter().copied().collect())?;
            if doc.nodes.len().saturating_add(ids.len()) > budget.max_nodes {
                return Err(error("nodes", "clone exceeds node budget"));
            }
            let previous = doc.layout(source).copied();
            let slot = match (previous, policy) {
                (Some(previous), _) => doc.destination_slot(parent, previous, policy, registry)?,
                (None, ReparentLayout::Explicit(slot)) => slot,
                (None, ReparentLayout::Reset) => doc.default_slot(parent, registry)?,
                (None, ReparentLayout::Preserve) => {
                    return Err(error("source", "root has no placement to preserve"));
                }
            };
            let mut identities = BTreeMap::new();
            let mut generated = BTreeSet::new();
            for id in &ids {
                let fresh = SystemIdGenerator.generate();
                if doc.nodes.contains_key(&fresh) || !generated.insert(fresh) {
                    return Err(error("id", "identity generator collision"));
                }
                identities.insert(*id, fresh);
            }
            let mut used_names: BTreeSet<String> =
                doc.nodes.values().map(|node| node.name.clone()).collect();
            for id in ids {
                let mut cloned = doc.nodes[&id].clone();
                if let Some(instance) = &mut cloned.resource_instance {
                    instance.instance = SystemIdGenerator.generate();
                }
                cloned.id = identities[&id];
                let base = format!("{}_copy", cloned.name);
                let mut name = base.clone();
                let mut suffix = 2;
                while !used_names.insert(name.clone()) {
                    name = format!("{base}_{suffix}");
                    suffix += 1;
                }
                cloned.name = name;
                for link in &mut cloned.children {
                    link.child = identities[&link.child];
                }
                doc.nodes.insert(cloned.id, cloned);
            }
            let public_slots: Vec<_> = doc
                .public_slots
                .values()
                .filter(|s| identities.contains_key(&s.target))
                .cloned()
                .collect();
            for mut slot in public_slots {
                slot.id = SystemIdGenerator.generate();
                slot.target = identities[&slot.target];
                slot.name = format!("{}_{}", slot.name, slot.id);
                doc.public_slots.insert(slot.id, slot);
            }
            let root = identities[&source];
            let target = &mut doc
                .nodes
                .get_mut(&parent)
                .ok_or_else(|| error("parent", "missing destination"))?
                .children;
            if index > target.len() {
                return Err(error("index", "insertion index out of bounds"));
            }
            target.insert(
                index,
                ChildLink {
                    public_slot: None,
                    child: root,
                    slot,
                },
            );
            Ok(ClonedLayoutSubtree { root, identities })
        })
    }
    pub(crate) fn subtree_ids(&self, root: UiNodeId) -> Vec<UiNodeId> {
        let mut pending = vec![root];
        let mut result = Vec::new();
        while let Some(id) = pending.pop() {
            result.push(id);
            pending.extend(self.nodes[&id].children.iter().rev().map(|link| link.child));
        }
        result
    }
    pub fn default_slot(
        &self,
        parent: UiNodeId,
        registry: &WidgetFactoryRegistry,
    ) -> Result<StoredSlot, LayoutError> {
        let node = self
            .nodes
            .get(&parent)
            .ok_or_else(|| error("parent", "missing destination"))?;
        match registry.layout_descriptor(&node.tag).map(|d| d.child_slot) {
            Some(SlotParentKind::Dock) => {
                for region in [
                    StoredDockRegion::Center,
                    StoredDockRegion::Top,
                    StoredDockRegion::Bottom,
                    StoredDockRegion::Left,
                    StoredDockRegion::Right,
                ] {
                    if !node.children.iter().any(|link| matches!(link.slot, StoredSlot::Dock { region: occupied, .. } if region == occupied)) { return Ok(StoredSlot::dock(region)); }
                }
                Err(error("dock.region", "all five Dock regions are occupied"))
            }
            Some(SlotParentKind::Grid) => {
                let columns = if node.tag == "UniformGridPanel" {
                    node.attributes
                        .get("columns")
                        .and_then(|v| v.parse::<u32>().ok())
                        .unwrap_or(1)
                } else {
                    1
                };
                if !(1..=65536).contains(&columns) {
                    return Err(error("columns", "columns must be 1..=65536"));
                }
                let occupied: BTreeSet<_> = node
                    .children
                    .iter()
                    .filter_map(|link| match link.slot {
                        StoredSlot::Grid { row, column, .. } => Some((row, column)),
                        _ => None,
                    })
                    .collect();
                // At most n+1 candidates are needed for n occupied positions.
                for index in 0..=node.children.len() as u32 {
                    let row = index / columns;
                    if row > u16::MAX as u32 {
                        break;
                    }
                    let position = (row as u16, (index % columns) as u16);
                    if !occupied.contains(&position) {
                        return Ok(StoredSlot::grid(position.0, position.1));
                    }
                }
                Err(error("grid.cell", "no available default grid position"))
            }
            _ => default_slot(registry, &node.tag),
        }
    }
    fn destination_slot(
        &self,
        parent: UiNodeId,
        previous: StoredSlot,
        policy: ReparentLayout,
        registry: &WidgetFactoryRegistry,
    ) -> Result<StoredSlot, LayoutError> {
        match policy {
            ReparentLayout::Preserve => Ok(previous),
            ReparentLayout::Explicit(slot) => Ok(slot),
            ReparentLayout::Reset => self.default_slot(parent, registry),
        }
    }
    /// Validates graph/Slots/container parameters, then lowers without XML or widget construction.
    /// Arbitrary visual properties, resources, and bindings still require controlled build validation.
    pub fn to_ir(
        &self,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<LoweredLayoutDocument, LayoutError> {
        self.validate_tree(registry, budget)?;
        Ok(self.lower_unchecked())
    }
    fn lower_unchecked(&self) -> LoweredLayoutDocument {
        self.lower_root_unchecked(self.root)
    }
    fn lower_root_unchecked(&self, root: UiNodeId) -> LoweredLayoutDocument {
        let keys = self.source_keys();
        self.lower_root_with_keys(root, &keys)
    }
    fn source_keys(&self) -> BTreeMap<UiNodeId, SourceElementKey> {
        self.nodes
            .keys()
            .enumerate()
            .map(|(index, id)| (*id, SourceElementKey::new(index as u64 + 1)))
            .collect()
    }
    fn lower_root_with_keys(
        &self,
        root: UiNodeId,
        keys: &BTreeMap<UiNodeId, SourceElementKey>,
    ) -> LoweredLayoutDocument {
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
        LoweredLayoutDocument {
            document: UiDocument {
                root: elements.remove(&root).expect("validated root"),
            },
            sources,
            resource_mounts,
        }
    }

    pub fn encode(
        &self,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Vec<u8>, LayoutError> {
        self.validate_tree(registry, budget)?;
        if self.schema_version == RESOURCE_DOCUMENT_SCHEMA_VERSION {
            return self.encode_resource_document(budget);
        }
        let stored = StoredDocument {
            schema_version: self.schema_version,
            behavior: self.behavior.clone(),
            title: self.title.clone(),
            root: self.root,
            nodes: self.nodes.values().cloned().collect(),
            stylesheet: self.stylesheet.clone(),
        };
        let bytes =
            serde_json::to_vec_pretty(&stored).map_err(|e| error("codec", e.to_string()))?;
        if bytes.len() > budget.max_bytes {
            return Err(error("codec", "encoded byte budget exceeded"));
        }
        Ok(bytes)
    }
    pub fn decode(
        bytes: &[u8],
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Self, LayoutError> {
        if bytes.len() > budget.max_bytes {
            return Err(error("codec", "input byte budget exceeded"));
        }
        let version: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|e| error("codec", e.to_string()))?;
        if version["schema_version"].as_u64() == Some(5) {
            return Self::decode_resource_document(bytes, registry, budget);
        }
        let stored: StoredDocument =
            serde_json::from_slice(bytes).map_err(|e| error("codec", e.to_string()))?;
        if !matches!(
            stored.schema_version,
            LAYOUT_DOCUMENT_SCHEMA_VERSION
                | BEHAVIOR_DOCUMENT_SCHEMA_VERSION
                | RESOURCE_DOCUMENT_SCHEMA_VERSION
        ) {
            return Err(error(
                "schema_version",
                "only schema 3 or 4 is accepted; legacy migration must be explicit",
            ));
        }
        if stored.nodes.len() > budget.max_nodes {
            return Err(error("nodes", "node budget exceeded"));
        }
        let mut nodes = BTreeMap::new();
        for node in stored.nodes {
            if nodes.insert(node.id, node).is_some() {
                return Err(error("nodes", "duplicate persistent node identity"));
            }
        }
        let document = Self {
            schema_version: stored.schema_version,
            behavior: stored.behavior,
            attachment: None,
            public_slots: BTreeMap::new(),
            title: stored.title,
            root: stored.root,
            nodes,
            stylesheet: stored.stylesheet,
        };
        document.validate_tree(registry, budget)?;
        Ok(document)
    }
}

/// Built-in author widgets that can be created atomically by the schema-3 adapter.
/// This is the shared Palette/discovery/creation contract; no factories are invoked.
pub fn author_widget_tags(registry: &WidgetFactoryRegistry) -> Vec<String> {
    registry
        .descriptors()
        .into_iter()
        .filter(|descriptor| {
            if !descriptor.builtin {
                return false;
            }
            let Some(layout) = registry.layout_descriptor(&descriptor.tag) else {
                return false;
            };
            if layout.capability != WidgetLayoutCapability::Slot
                || (layout.child_topology != LayoutChildTopology::Widgets
                    && layout.child_slot != SlotParentKind::Dock)
                || layout.participation != Some(eui::LayoutParticipation::Flow)
            {
                return false;
            }
            match descriptor.child_policy {
                WidgetChildPolicy::None => layout.child_slot == SlotParentKind::None,
                WidgetChildPolicy::Single | WidgetChildPolicy::OptionalSingle => {
                    layout.child_slot == SlotParentKind::None
                }
                WidgetChildPolicy::Multiple => default_slot(registry, &descriptor.tag).is_ok(),
                WidgetChildPolicy::KeyedMultiple => layout.child_slot == SlotParentKind::Dock,
            }
        })
        .map(|descriptor| descriptor.tag)
        .collect()
}

/// Accept canonical tags plus the legacy case/underscore aliases, including Panel.
pub fn author_widget_tag(registry: &WidgetFactoryRegistry, value: &str) -> Option<String> {
    let normalized = value.replace('_', "").to_ascii_lowercase();
    let normalized = if normalized == "panel" {
        "anchorpanel"
    } else {
        &normalized
    };
    author_widget_tags(registry)
        .into_iter()
        .find(|tag| tag.to_ascii_lowercase() == normalized)
}

/// Discover canonical names and backwards-compatible action spellings from one tag list.
pub fn author_widget_kind_values(registry: &WidgetFactoryRegistry) -> Vec<String> {
    let mut values = BTreeSet::new();
    for tag in author_widget_tags(registry) {
        let snake: String = tag
            .chars()
            .enumerate()
            .flat_map(|(index, ch)| {
                let mut part = String::new();
                if index > 0 && ch.is_ascii_uppercase() {
                    part.push('_');
                }
                part.push(ch.to_ascii_lowercase());
                part.chars().collect::<Vec<_>>()
            })
            .collect();
        values.insert(snake);
        values.insert(tag.to_ascii_lowercase());
        values.insert(tag);
    }
    if values.contains("AnchorPanel") {
        values.insert("panel".into());
    }
    values.into_iter().collect()
}

pub fn default_slot(
    registry: &WidgetFactoryRegistry,
    parent_tag: &str,
) -> Result<StoredSlot, LayoutError> {
    let parent = registry
        .layout_descriptor(parent_tag)
        .ok_or_else(|| error("parent", "unregistered parent"))?;
    match parent.child_slot {
        SlotParentKind::Grid => Ok(StoredSlot::grid(0, 0)),
        SlotParentKind::Wrap => Ok(StoredSlot::Wrap {
            item: StoredItemLayout::default(),
        }),
        SlotParentKind::Dock => Ok(StoredSlot::dock(StoredDockRegion::Center)),
        SlotParentKind::Anchor => Ok(AnchorSlot::default().into()),
        SlotParentKind::Overlay => Ok(OverlaySlot::default().into()),
        SlotParentKind::HorizontalLinear | SlotParentKind::VerticalLinear => {
            Ok(LinearSlot::default().into())
        }
        SlotParentKind::None
            if matches!(
                registry
                    .descriptor(parent_tag)
                    .map(|descriptor| descriptor.child_policy),
                Some(WidgetChildPolicy::Single | WidgetChildPolicy::OptionalSingle)
            ) =>
        {
            Ok(StoredSlot::Content {})
        }
        _ => Err(error("parent", "parent has no stored slot contract")),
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
fn layout_bypass(key: &str) -> bool {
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
pub(crate) fn bypass_attribute(key: &str) -> bool {
    layout_bypass(key)
        || matches!(
            key.trim().to_ascii_lowercase().as_str(),
            "id" | "name" | "tag" | "text" | "visible" | "style"
        )
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredDocument {
    schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    behavior: Option<crate::behavior::UiEmbeddedBehavior>,
    title: String,
    root: UiNodeId,
    nodes: Vec<UiLayoutNode>,
    stylesheet: String,
}

fn unique_attributes<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, String>, D::Error> {
    struct Unique;
    impl<'de> serde::de::Visitor<'de> for Unique {
        type Value = BTreeMap<String, String>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("unique attribute names")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut result = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, String>()? {
                if result.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom("duplicate attribute"));
                }
            }
            Ok(result)
        }
    }
    deserializer.deserialize_map(Unique)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::layout::{AnchorAxis, ItemLayout, LayoutSize};
    use math::Vec2;

    fn fixture() -> (LayoutDocument, WidgetFactoryRegistry, UiNodeId, UiNodeId) {
        let registry = WidgetFactoryRegistry::new();
        let mut document = LayoutDocument::new("Layout", UiLayoutNode::new("AnchorPanel"));
        let slot = AnchorSlot {
            item: ItemLayout {
                size: LayoutSize {
                    width: LayoutLength::Pixels(160.5),
                    height: LayoutLength::Auto,
                },
                ..Default::default()
            },
            x: AnchorAxis::Point {
                at: 0.0,
                offset: 12.75,
            },
            ..Default::default()
        }
        .into();
        let group = document
            .add_node(
                document.root,
                0,
                UiLayoutNode::new("VBox"),
                slot,
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        let leaf = document
            .add_node(
                group,
                0,
                UiLayoutNode::new("Button"),
                LinearSlot::default().into(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        (document, registry, group, leaf)
    }
    #[test]
    fn schema_three_codec_roundtrip_has_only_ordered_edge_layout() {
        let (document, registry, _, _) = fixture();
        let bytes = document.encode(&registry, LayoutBudget::default()).unwrap();
        let decoded = LayoutDocument::decode(&bytes, &registry, LayoutBudget::default()).unwrap();
        assert_eq!(decoded, document);
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(value["schema_version"], 3);
        for node in value["nodes"].as_array().unwrap() {
            assert!(node.get("position").is_none());
            assert!(node.get("size").is_none());
            assert!(node.get("slot").is_none());
            assert!(node.get("parent").is_none());
        }
        for version in [2, 5] {
            let mut value = value.clone();
            value["schema_version"] = version.into();
            assert!(
                LayoutDocument::decode(
                    &serde_json::to_vec(&value).unwrap(),
                    &registry,
                    LayoutBudget::default()
                )
                .is_err()
            );
        }
    }

    #[test]
    fn schema_four_roundtrip_preserves_version_and_schema_three_stays_three() {
        let (mut document, registry, _, _) = fixture();
        let legacy = document.encode(&registry, LayoutBudget::default()).unwrap();
        assert_eq!(
            LayoutDocument::decode(&legacy, &registry, LayoutBudget::default())
                .unwrap()
                .schema_version,
            3
        );
        document.schema_version = BEHAVIOR_DOCUMENT_SCHEMA_VERSION;
        let bytes = document.encode(&registry, LayoutBudget::default()).unwrap();
        let decoded = LayoutDocument::decode(&bytes, &registry, LayoutBudget::default()).unwrap();
        assert_eq!(decoded, document);
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["schema_version"],
            4
        );
    }

    #[test]
    fn pretty_codec_keeps_compact_input_semantics_and_checks_formatted_output_budget() {
        let (mut document, registry, group, leaf) = fixture();
        for schema_version in [3, 4, 5] {
            document.schema_version = schema_version;
            let bytes = document.encode(&registry, LayoutBudget::default()).unwrap();
            let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            let compact = serde_json::to_vec(&value).unwrap();
            assert!(compact.len() < bytes.len());
            let decoded =
                LayoutDocument::decode(&compact, &registry, LayoutBudget::default()).unwrap();
            assert_eq!(decoded, document);
            assert_eq!(decoded.nodes[&group].children[0].child, leaf);
            assert_eq!(
                decoded.encode(&registry, LayoutBudget::default()).unwrap(),
                bytes
            );
            let text = std::str::from_utf8(&bytes).unwrap();
            assert!(text.starts_with(&format!("{{\n  \"schema_version\": {schema_version},")));
            assert!(!text.ends_with('\n'));
            let reopened =
                LayoutDocument::decode(&bytes, &registry, LayoutBudget::default()).unwrap();
            assert_eq!(reopened, document);

            let exact_budget = LayoutBudget {
                max_bytes: bytes.len(),
                ..LayoutBudget::default()
            };
            assert_eq!(document.encode(&registry, exact_budget).unwrap(), bytes);
            let compact_only_budget = LayoutBudget {
                max_bytes: compact.len(),
                ..LayoutBudget::default()
            };
            assert!(LayoutDocument::decode(&compact, &registry, compact_only_budget).is_ok());
            let error = document.encode(&registry, compact_only_budget).unwrap_err();
            assert_eq!(error.reason, "encoded byte budget exceeded");
        }
    }

    #[test]
    fn transient_layout_index_resolves_parent_slot_and_order_once() {
        let (document, _, group, leaf) = fixture();
        let index = document.build_index().unwrap();

        assert_eq!(index.len(), document.nodes.len() - 1);
        assert_eq!(index.parent_of(group), Some(document.root));
        assert_eq!(index.parent_of(leaf), Some(group));
        assert_eq!(index.position(group), Some(0));
        assert_eq!(index.position(leaf), Some(0));
        assert_eq!(index.layout(leaf), document.layout(leaf));
        assert!(index.parent_of(document.root).is_none());
    }

    #[test]
    fn transient_layout_index_rejects_duplicate_incoming_edges() {
        let (mut document, _, group, leaf) = fixture();
        document
            .nodes
            .get_mut(&document.root)
            .unwrap()
            .children
            .push(ChildLink {
                public_slot: None,
                child: leaf,
                slot: LinearSlot::default().into(),
            });

        let error = document.build_index().unwrap_err();
        assert!(error.to_string().contains("multiple incoming edges"));
        assert!(
            document.nodes[&document.root]
                .children
                .iter()
                .any(|link| link.child == leaf)
        );
        assert!(
            document.nodes[&group]
                .children
                .iter()
                .any(|link| link.child == leaf)
        );
    }
    #[test]
    fn decode_rejects_duplicate_identity_unknown_fields_and_duplicate_attributes() {
        let (document, registry, _, _) = fixture();
        let bytes = document.encode(&registry, LayoutBudget::default()).unwrap();
        let base: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        let compact = serde_json::to_vec(&base).unwrap();
        let mut duplicate = base.clone();
        let nodes = duplicate["nodes"].as_array_mut().unwrap();
        nodes.push(nodes[0].clone());
        assert!(
            LayoutDocument::decode(
                &serde_json::to_vec(&duplicate).unwrap(),
                &registry,
                LayoutBudget::default()
            )
            .is_err()
        );
        let mut legacy = base;
        legacy["nodes"][0]["position"] = serde_json::json!([0, 0]);
        assert!(
            LayoutDocument::decode(
                &serde_json::to_vec(&legacy).unwrap(),
                &registry,
                LayoutBudget::default()
            )
            .is_err()
        );
        for (bytes, marker) in [
            (bytes, "\"attributes\": {}"),
            (compact, "\"attributes\":{}"),
        ] {
            let source = String::from_utf8(bytes).unwrap();
            let text = source.replacen(
                marker,
                "\"attributes\":{\"class\":\"a\",\"class\":\"b\"}",
                1,
            );
            assert_ne!(text, source, "duplicate-attribute fixture was not inserted");
            assert!(
                LayoutDocument::decode(text.as_bytes(), &registry, LayoutBudget::default())
                    .is_err()
            );
        }
    }
    #[test]
    fn rejected_layout_reparent_and_delete_leave_previous_document_intact() {
        let (mut document, registry, group, leaf) = fixture();
        let previous = document.clone();
        assert!(
            document
                .set_layout(
                    leaf,
                    AnchorSlot::default().into(),
                    &registry,
                    LayoutBudget::default()
                )
                .is_err()
        );
        assert_eq!(document, previous);
        assert!(
            document
                .reparent(
                    group,
                    leaf,
                    0,
                    ReparentLayout::Reset,
                    &registry,
                    LayoutBudget::default()
                )
                .is_err()
        );
        assert_eq!(document, previous);
        assert!(
            document
                .delete_subtree(document.root, &registry, LayoutBudget::default())
                .is_err()
        );
        assert_eq!(document, previous);
        assert!(
            document
                .set_layout(
                    document.root,
                    AnchorSlot::default().into(),
                    &registry,
                    LayoutBudget::default()
                )
                .is_err()
        );
        assert_eq!(document, previous);
    }
    #[test]
    fn reparent_reset_replaces_incoming_slot_and_reorder_preserves_sibling_identity() {
        let (mut document, registry, group, first) = fixture();
        let second = document
            .add_node(
                group,
                1,
                UiLayoutNode::new("Label"),
                LinearSlot::default().into(),
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        document
            .reorder(second, 0, &registry, LayoutBudget::default())
            .unwrap();
        assert_eq!(
            document.nodes[&group]
                .children
                .iter()
                .map(|link| link.child)
                .collect::<Vec<_>>(),
            [second, first]
        );
        document
            .reparent(
                first,
                document.root,
                1,
                ReparentLayout::Reset,
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        assert_eq!(document.parent_of(first), Some(document.root));
        assert!(matches!(
            document.layout(first),
            Some(StoredSlot::Anchor { .. })
        ));
        assert_eq!(document.nodes[&group].children[0].child, second);
        let removed = document
            .delete_subtree(group, &registry, LayoutBudget::default())
            .unwrap();
        assert!(removed.contains(&group) && removed.contains(&second));
        assert!(document.nodes.contains_key(&first));
        assert!(document.layout(group).is_none());
    }
    #[test]
    fn cloning_changes_all_identities_and_preserves_internal_slot_values() {
        let (mut document, registry, group, leaf) = fixture();
        let original_slot = *document.layout(leaf).unwrap();
        let original_group_slot = *document.layout(group).unwrap();
        let cloned = document
            .clone_subtree(
                group,
                document.root,
                1,
                ReparentLayout::Preserve,
                &registry,
                LayoutBudget::default(),
            )
            .unwrap();
        assert_ne!(cloned.root, group);
        assert_ne!(cloned.identities[&leaf], leaf);
        assert_eq!(
            document.nodes[&cloned.root].name,
            format!("{}_copy", document.nodes[&group].name)
        );
        assert_eq!(
            document.nodes[&cloned.identities[&leaf]].name,
            format!("{}_copy", document.nodes[&leaf].name)
        );
        assert_eq!(
            document.layout(cloned.identities[&leaf]),
            Some(&original_slot)
        );
        assert_eq!(document.layout(cloned.root), Some(&original_group_slot));
        assert_eq!(
            document.parent_of(cloned.identities[&leaf]),
            Some(cloned.root)
        );
        assert_eq!(document.parent_of(leaf), Some(group));
    }
    #[test]
    fn cloning_uses_short_unique_names_across_existing_nodes_and_repeated_subtrees() {
        let (mut document, registry, group, leaf) = fixture();
        document.nodes.get_mut(&group).unwrap().name = "panel".into();
        document.nodes.get_mut(&leaf).unwrap().name = "button".into();
        for name in ["panel_copy", "button_copy", "button_copy_2"] {
            let mut node = UiLayoutNode::new("Label");
            node.name = name.into();
            document
                .add_node(
                    document.root,
                    document.nodes[&document.root].children.len(),
                    node,
                    AnchorSlot::default().into(),
                    &registry,
                    LayoutBudget::default(),
                )
                .unwrap();
        }
        let originals = document.nodes.clone();
        for (group_name, leaf_name) in [
            ("panel_copy_2", "button_copy_3"),
            ("panel_copy_3", "button_copy_4"),
        ] {
            let cloned = document
                .clone_subtree(
                    group,
                    document.root,
                    1,
                    ReparentLayout::Preserve,
                    &registry,
                    LayoutBudget::default(),
                )
                .unwrap();
            assert_eq!(document.nodes[&cloned.root].name, group_name);
            assert_eq!(document.nodes[&cloned.identities[&leaf]].name, leaf_name);
            assert_ne!(cloned.root, group);
            assert_ne!(cloned.identities[&leaf], leaf);
            let names: BTreeSet<_> = document
                .nodes
                .values()
                .map(|node| node.name.as_str())
                .collect();
            assert_eq!(names.len(), document.nodes.len());
            for (id, original) in &originals {
                // The root acquires the new child, but original names and identities stay unchanged.
                assert_eq!(document.nodes[id].name, original.name);
                assert_eq!(document.nodes[id].id, original.id);
            }
        }
    }
    #[test]
    fn same_validation_rejects_orphans_duplicate_parents_cycles_and_budgets() {
        let (document, registry, group, leaf) = fixture();
        let mut orphan = document.clone();
        let extra = UiLayoutNode::new("Label");
        orphan.nodes.insert(extra.id, extra);
        assert!(
            orphan
                .validate_tree(&registry, LayoutBudget::default())
                .is_err()
        );
        let mut duplicate = document.clone();
        duplicate
            .nodes
            .get_mut(&document.root)
            .unwrap()
            .children
            .push(ChildLink {
                public_slot: None,
                child: leaf,
                slot: AnchorSlot::default().into(),
            });
        assert!(
            duplicate
                .encode(&registry, LayoutBudget::default())
                .is_err()
        );
        let mut cycle = document.clone();
        cycle
            .nodes
            .get_mut(&document.root)
            .unwrap()
            .children
            .clear();
        cycle
            .nodes
            .get_mut(&group)
            .unwrap()
            .children
            .push(ChildLink {
                public_slot: None,
                child: group,
                slot: LinearSlot::default().into(),
            });
        assert!(
            cycle
                .validate_tree(&registry, LayoutBudget::default())
                .is_err()
        );
        for budget in [
            LayoutBudget {
                max_nodes: 2,
                ..Default::default()
            },
            LayoutBudget {
                max_depth: 1,
                ..Default::default()
            },
            LayoutBudget {
                max_text_bytes: 1,
                ..Default::default()
            },
        ] {
            assert!(document.validate_tree(&registry, budget).is_err());
        }
        let bytes = document.encode(&registry, LayoutBudget::default()).unwrap();
        assert!(
            LayoutDocument::decode(
                &bytes,
                &registry,
                LayoutBudget {
                    max_bytes: 1,
                    ..Default::default()
                }
            )
            .is_err()
        );
    }
    #[test]
    fn attributes_and_effective_css_cannot_bypass_typed_layout() {
        let (document, registry, group, _) = fixture();
        for key in [
            "slot-width",
            "slot_x",
            "width",
            "position",
            "size",
            "margin",
            "id",
            "text",
        ] {
            let mut candidate = document.clone();
            candidate
                .nodes
                .get_mut(&group)
                .unwrap()
                .attributes
                .insert(key.into(), "10".into());
            assert!(
                candidate
                    .validate_tree(&registry, LayoutBudget::default())
                    .is_err(),
                "{key}"
            );
        }
        let mut candidate = document.clone();
        candidate.stylesheet = "VBox { width: 100px; }".into();
        assert!(
            candidate
                .validate_tree(&registry, LayoutBudget::default())
                .is_err()
        );
        let mut candidate = document;
        candidate
            .nodes
            .get_mut(&group)
            .unwrap()
            .attributes
            .insert("gap".into(), "-8".into());
        assert!(
            candidate
                .validate_tree(&registry, LayoutBudget::default())
                .is_err()
        );
    }
    #[test]
    fn slot_numeric_rules_and_parent_axis_contract_use_eui_values() {
        let registry = WidgetFactoryRegistry::new();
        let stretched = AnchorSlot {
            x: AnchorAxis::Stretch {
                min: 0.0,
                max: 1.0,
                start_inset: 0.0,
                end_inset: 0.0,
            },
            item: ItemLayout {
                size: LayoutSize {
                    width: LayoutLength::Pixels(12.0),
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(StoredSlot::from(stretched).validate().is_err());
        let bad = AnchorSlot {
            pivot: Vec2::new(f32::NAN, 0.0),
            ..Default::default()
        };
        assert!(StoredSlot::from(bad).validate().is_err());
        let grow = LinearSlot {
            grow: 1.0,
            item: ItemLayout {
                size: LayoutSize {
                    width: LayoutLength::Pixels(10.0),
                    height: LayoutLength::Auto,
                },
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(validate_slot_parent(&registry, "HBox", "Button", grow.into()).is_err());
        assert!(validate_slot_parent(&registry, "VBox", "Button", grow.into()).is_ok());
    }
    #[test]
    fn ir_preserves_author_names_and_fractional_layout_with_separate_sources() {
        let (mut document, registry, group, leaf) = fixture();
        document.nodes.get_mut(&leaf).unwrap().name = "move-button".into();
        document.nodes.get_mut(&leaf).unwrap().text = "Move".into();
        document
            .nodes
            .get_mut(&leaf)
            .unwrap()
            .attributes
            .insert("class".into(), "primary".into());
        let lowered = document.to_ir(&registry, LayoutBudget::default()).unwrap();
        let group_ir = &lowered.document.root.children[0];
        assert_eq!(group_ir.attributes["slot-width"], "160.5px");
        assert_eq!(group_ir.attributes["slot-x"], "point(0, 12.75px)");
        let leaf_ir = &group_ir.children[0];
        assert_eq!(leaf_ir.attributes["id"], "move-button");
        assert_eq!(leaf_ir.attributes["class"], "primary");
        assert_eq!(lowered.sources[&leaf_ir.source_key.unwrap()], leaf);
        assert_eq!(lowered.sources[&group_ir.source_key.unwrap()], group);
        assert_eq!(lowered.sources.len(), document.nodes.len());
    }
    #[test]
    fn custom_factory_is_never_called_by_codec_validation() {
        let (mut document, mut registry, _, leaf) = fixture();
        registry
            .register("UnsafeCustom", |_, _| {
                panic!("validation must not invoke factories")
            })
            .unwrap();
        document.nodes.get_mut(&leaf).unwrap().tag = "UnsafeCustom".into();
        assert!(document.encode(&registry, LayoutBudget::default()).is_err());
    }
}
