//! Immutable author clipboard forests. No project/session or mutable source is retained.
use super::*;
use eui::declarative::StyleSource;

/// Clipboard schema is independent from the persisted author document schema.
/// Root links retain their source placement; insertion adapts only these links.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutFragment {
    schema_id: String,
    schema_version: u32,
    pub(crate) roots: Vec<ChildLink>,
    pub(crate) nodes: Vec<UiLayoutNode>,
    pub(crate) stylesheet: String,
    pub(crate) public_slots: BTreeMap<UiPublicSlotId, UiPublicSlot>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ResourceFragment {
    schema_id: String,
    schema_version: u32,
    roots: Vec<ChildLink>,
    nodes: Vec<super::composition::ResourceNode>,
    stylesheet: String,
    #[serde(default, deserialize_with = "crate::resource_instance::unique_map")]
    public_slots: BTreeMap<UiPublicSlotId, UiPublicSlot>,
}

impl LayoutFragment {
    pub fn encode(
        &self,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<String, LayoutError> {
        self.validate(registry, budget)?;
        let payload = serde_json::to_string(&ResourceFragment {
            schema_id: self.schema_id.clone(),
            schema_version: 1,
            roots: self.roots.clone(),
            nodes: self.nodes.iter().map(Into::into).collect(),
            stylesheet: self.stylesheet.clone(),
            public_slots: self.public_slots.clone(),
        })
        .map_err(|e| error("fragment", e.to_string()))?;
        if payload.len() > budget.max_bytes {
            return Err(error("fragment", "clipboard byte budget exceeded"));
        }
        Ok(payload)
    }

    pub fn decode(
        payload: &str,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Self, LayoutError> {
        let fragment = Self::parse(payload, budget)?;
        fragment.validate(registry, budget)?;
        Ok(fragment)
    }

    /// Decode input for costing only. Command execution must use `decode`
    /// so that topology, styles and registry contracts are checked as well.
    pub(crate) fn parse(payload: &str, budget: LayoutBudget) -> Result<Self, LayoutError> {
        if payload.len() > budget.max_bytes {
            return Err(error("fragment", "clipboard byte budget exceeded"));
        }
        let stored: ResourceFragment =
            serde_json::from_str(payload).map_err(|e| error("fragment", e.to_string()))?;
        Ok(Self {
            schema_id: stored.schema_id,
            schema_version: stored.schema_version,
            roots: stored.roots,
            nodes: stored
                .nodes
                .into_iter()
                .map(super::composition::ResourceNode::into_node)
                .collect(),
            stylesheet: stored.stylesheet,
            public_slots: stored.public_slots,
        })
    }

    /// Pin the original CSS declarations before changing the selector identity.
    pub(crate) fn apply_copy_style(
        node: &mut UiLayoutNode,
        copied_name: String,
        source_styles: &StyleSheet,
        destination_styles: &StyleSheet,
    ) -> Result<(), LayoutError> {
        let original_name = node.name.clone();
        let mut element = UiElement {
            source_key: None,
            tag: node.tag.clone(),
            attributes: node.attributes.clone(),
            children: Vec::new(),
            text: node.text.clone(),
        };
        element
            .attributes
            .insert("id".into(), original_name.clone());
        let style = source_styles
            .resolve(&element)
            .map_err(|e| error("stylesheet", e.to_string()))?;
        if node.resource_instance.is_some() && !style.properties().is_empty() {
            return Err(error(
                "fragment",
                "resource-instance CSS cannot be materialized as builtin overrides",
            ));
        }
        for (key, value) in style.sources() {
            let raw = match value {
                StyleSource::Inherited => continue,
                StyleSource::Literal(value) => value.clone(),
                StyleSource::ThemeToken(value) => format!("token({value})"),
            };
            node.attributes.entry(key.clone()).or_insert(raw);
        }
        node.name = copied_name;
        element.attributes = node.attributes.clone();
        element.attributes.insert("id".into(), node.name.clone());
        let destination = destination_styles
            .resolve(&element)
            .map_err(|e| error("stylesheet", e.to_string()))?;
        if let Some(key) = destination
            .properties()
            .keys()
            .find(|key| !node.attributes.contains_key(*key))
        {
            return Err(error(
                "stylesheet",
                format!(
                    "destination introduces {key} on copied {}; paste cannot preserve appearance",
                    original_name
                ),
            ));
        }
        Ok(())
    }

    /// Root links may move to another container. Preserve compatible geometry,
    /// allocating a fresh cell or region for exclusive Grid/Dock placements.
    pub(crate) fn adapt_slot<E>(
        registry: &WidgetFactoryRegistry,
        parent: &str,
        child: &str,
        previous: StoredSlot,
        default: impl FnOnce() -> Result<StoredSlot, E>,
    ) -> Result<StoredSlot, E> {
        if validate_slot_parent(registry, parent, child, previous).is_err() {
            return default();
        }
        match previous {
            StoredSlot::Grid {
                item,
                horizontal,
                vertical,
                ..
            }
            | StoredSlot::Dock {
                item,
                horizontal,
                vertical,
                ..
            } => {
                let mut slot = default()?;
                if let StoredSlot::Grid {
                    item: next,
                    horizontal: h,
                    vertical: v,
                    ..
                }
                | StoredSlot::Dock {
                    item: next,
                    horizontal: h,
                    vertical: v,
                    ..
                } = &mut slot
                {
                    *next = item;
                    *h = horizontal;
                    *v = vertical;
                }
                Ok(slot)
            }
            _ => Ok(previous),
        }
    }

    fn validate(
        &self,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<(), LayoutError> {
        if self.schema_version != 1
            || self.schema_id != "cell.ui.fragment"
            || self.roots.is_empty()
            || self.nodes.is_empty()
            || self.nodes.len() > budget.max_nodes
        {
            return Err(error("fragment", "invalid clipboard schema or node budget"));
        }
        let mut nodes: BTreeMap<_, _> = self
            .nodes
            .iter()
            .map(|node| (node.id, node.clone()))
            .collect();
        if nodes.len() != self.nodes.len() {
            return Err(error("fragment", "duplicate clipboard identity"));
        }
        let mut root = UiLayoutNode::new("OverlayPanel");
        if nodes.contains_key(&root.id) {
            return Err(error("fragment", "identity generator collision"));
        }
        while nodes.values().any(|node| node.name == root.name) {
            root.name.push('_');
        }
        for link in &self.roots {
            link.slot.validate()?;
            root.children.push(ChildLink {
                public_slot: None,
                child: link.child,
                slot: default_slot(registry, "OverlayPanel")?,
            });
        }
        let root_id = root.id;
        nodes.insert(root_id, root);
        let document = LayoutDocument {
            plot_curves: Vec::new(),
            property_bindings: Vec::new(),
            schema_id: UI_SCHEMA_ID.into(),
            schema_version: LAYOUT_DOCUMENT_SCHEMA_VERSION,
            attachment: None,
            public_slots: self.public_slots.clone(),
            title: String::new(),
            root: root_id,
            nodes,
            stylesheet: self.stylesheet.clone(),
        };
        // The temporary forest wrapper is not part of the transferred node/depth budget.
        document.validate_tree(
            registry,
            LayoutBudget {
                max_nodes: budget.max_nodes.saturating_add(1),
                max_depth: budget.max_depth.saturating_add(1),
                ..budget
            },
        )
    }
}

impl LayoutDocument {
    /// Read-only selection normalization. Preserve document order and include a selected
    /// subtree only once even when its descendants are selected as well. The author root
    /// is never a clipboard object; other selected nodes remain eligible.
    pub fn copy_fragment(
        &self,
        selection: &[UiNodeId],
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<LayoutFragment, LayoutError> {
        self.validate_tree(registry, budget)?;
        if selection.iter().any(|id| !self.nodes.contains_key(id)) {
            return Err(error(
                "selection",
                "clipboard selection contains a missing node",
            ));
        }
        let selected: BTreeSet<_> = selection
            .iter()
            .copied()
            .filter(|id| *id != self.root)
            .collect();
        let mut roots = Vec::new();
        let mut nodes = Vec::new();
        let mut pending = vec![self.root];
        while let Some(id) = pending.pop() {
            if selected.contains(&id) {
                roots.push(ChildLink {
                    public_slot: None,
                    child: id,
                    slot: *self.layout(id).expect("validated non-root node"),
                });
                nodes.extend(
                    self.subtree_ids(id)
                        .into_iter()
                        .map(|id| self.nodes[&id].clone()),
                );
            } else {
                pending.extend(self.nodes[&id].children.iter().rev().map(|link| link.child));
            }
        }
        self.reject_bound_subtree_copy(&nodes.iter().map(|node| node.id).collect())?;
        let ids: BTreeSet<_> = nodes.iter().map(|n| n.id).collect();
        let public_slots: BTreeMap<_, _> = self
            .public_slots
            .iter()
            .filter(|(_, s)| ids.contains(&s.target))
            .map(|(id, s)| (*id, s.clone()))
            .collect();
        let fragment = LayoutFragment {
            schema_id: "cell.ui.fragment".into(),
            schema_version: 1,
            roots,
            nodes,
            stylesheet: self.stylesheet.clone(),
            public_slots,
        };
        fragment.validate(registry, budget)?;
        Ok(fragment)
    }

    /// Import an immutable forest into one container, allocating fresh persistent IDs.
    /// Source CSS is materialized per node, retaining theme expressions. Destination-only
    /// declarations are rejected rather than silently changing copied appearance.
    pub fn paste_fragment(
        &mut self,
        fragment: &LayoutFragment,
        parent: UiNodeId,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Vec<UiNodeId>, LayoutError> {
        fragment.validate(registry, budget)?;
        self.change(registry, budget, |doc| {
            doc.insert_fragment(fragment, Some(parent), None, registry, budget)
                .map(|pairs| pairs.into_iter().map(|(_, child)| child).collect())
        })
    }

    pub fn duplicate_subtrees(
        &mut self,
        selection: &[UiNodeId],
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Vec<UiNodeId>, LayoutError> {
        let fragment = self.copy_fragment(selection, registry, budget)?;
        self.change(registry, budget, |doc| {
            doc.insert_fragment(&fragment, None, None, registry, budget)
                .map(|pairs| pairs.into_iter().map(|(_, child)| child).collect())
        })
    }

    /// 原子复制选中的非根子树，并对指定的根节点应用目标 Slot（如 `Alt + 拖拽复制` 落点位置）。
    pub fn duplicate_subtrees_with_slots(
        &mut self,
        selection: &[UiNodeId],
        slot_overrides: &BTreeMap<UiNodeId, StoredSlot>,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Vec<UiNodeId>, LayoutError> {
        self.duplicate_subtrees_with_slots_pairs(selection, slot_overrides, registry, budget)
            .map(|pairs| pairs.into_iter().map(|(_, child)| child).collect())
    }

    /// 与 [`Self::duplicate_subtrees_with_slots`] 相同，但返回 `(source_root_id, cloned_root_id)` 映射。
    pub fn duplicate_subtrees_with_slots_pairs(
        &mut self,
        selection: &[UiNodeId],
        slot_overrides: &BTreeMap<UiNodeId, StoredSlot>,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Vec<(UiNodeId, UiNodeId)>, LayoutError> {
        let fragment = self.copy_fragment(selection, registry, budget)?;
        self.change(registry, budget, |doc| {
            doc.insert_fragment(&fragment, None, Some(slot_overrides), registry, budget)
        })
    }

    fn insert_fragment(
        &mut self,
        fragment: &LayoutFragment,
        parent: Option<UiNodeId>,
        slot_overrides: Option<&BTreeMap<UiNodeId, StoredSlot>>,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Vec<(UiNodeId, UiNodeId)>, LayoutError> {
        if self.nodes.len().saturating_add(fragment.nodes.len()) > budget.max_nodes {
            return Err(error("nodes", "paste exceeds node budget"));
        }
        let source_styles = StyleSheet::parse(&fragment.stylesheet)
            .map_err(|e| error("stylesheet", e.to_string()))?;
        let destination_styles =
            StyleSheet::parse(&self.stylesheet).map_err(|e| error("stylesheet", e.to_string()))?;
        let mut identities = BTreeMap::new();
        let mut generated = BTreeSet::new();
        let source_ids: BTreeSet<_> = fragment.nodes.iter().map(|node| node.id).collect();
        for node in &fragment.nodes {
            let id = SystemIdGenerator.generate();
            if self.nodes.contains_key(&id) || source_ids.contains(&id) || !generated.insert(id) {
                return Err(error("id", "identity generator collision"));
            }
            identities.insert(node.id, id);
        }
        let mut used_names: BTreeSet<_> =
            self.nodes.values().map(|node| node.name.clone()).collect();
        for source in &fragment.nodes {
            let mut node = source.clone();
            if let Some(instance) = &mut node.resource_instance {
                instance.instance = SystemIdGenerator.generate();
            }
            node.id = identities[&source.id];
            let base = format!("{}_copy", source.name);
            let mut name = base.clone();
            let mut suffix = 2;
            while !used_names.insert(name.clone()) {
                name = format!("{base}_{suffix}");
                suffix += 1;
            }
            LayoutFragment::apply_copy_style(&mut node, name, &source_styles, &destination_styles)?;
            for link in &mut node.children {
                link.child = identities[&link.child];
            }
            self.nodes.insert(node.id, node);
        }
        for source in fragment.public_slots.values() {
            let mut slot = source.clone();
            slot.id = SystemIdGenerator.generate();
            slot.target = identities[&slot.target];
            slot.name = format!("{}_{}", slot.name, slot.id);
            self.public_slots.insert(slot.id, slot);
        }
        let mut roots = Vec::new();
        for link in &fragment.roots {
            let (parent, index) = if let Some(parent) = parent {
                let target = self
                    .nodes
                    .get(&parent)
                    .ok_or_else(|| error("parent", "missing paste destination"))?;
                (parent, target.children.len())
            } else {
                let parent = self.parent_of(link.child).ok_or_else(|| {
                    error("source", "duplicate source must remain in this document")
                })?;
                let index = self.nodes[&parent]
                    .children
                    .iter()
                    .position(|child| child.child == link.child)
                    .expect("validated source")
                    + 1;
                (parent, index)
            };
            let child = identities[&link.child];
            let child_tag = if self.nodes[&child].resource_instance.is_some() {
                "OverlayPanel"
            } else {
                &self.nodes[&child].tag
            };
            let slot = if let Some(override_slot) =
                slot_overrides.and_then(|map| map.get(&link.child)).copied()
            {
                override_slot.validate()?;
                validate_slot_parent(registry, &self.nodes[&parent].tag, child_tag, override_slot)?;
                override_slot
            } else {
                LayoutFragment::adapt_slot(
                    registry,
                    &self.nodes[&parent].tag,
                    child_tag,
                    link.slot,
                    || self.default_slot(parent, registry),
                )?
            };
            self.nodes
                .get_mut(&parent)
                .expect("validated destination")
                .children
                .insert(
                    index,
                    ChildLink {
                        public_slot: None,
                        child,
                        slot,
                    },
                );
            roots.push((link.child, child));
        }
        Ok(roots)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(tag: &str) -> LayoutDocument {
        LayoutDocument::new("Clipboard", UiLayoutNode::new(tag))
    }
    fn add(doc: &mut LayoutDocument, parent: UiNodeId, tag: &str, name: &str) -> UiNodeId {
        let registry = WidgetFactoryRegistry::default();
        let mut node = UiLayoutNode::new(tag);
        node.name = name.into();
        let slot = doc.default_slot(parent, &registry).unwrap();
        doc.add_node(
            parent,
            doc.nodes[&parent].children.len(),
            node,
            slot,
            &registry,
            LayoutBudget::default(),
        )
        .unwrap()
    }

    #[test]
    fn ui_fragment_snapshot_survives_source_edit_delete_and_preserves_subtrees() {
        let registry = WidgetFactoryRegistry::default();
        let budget = LayoutBudget::default();
        let mut source = document("OverlayPanel");
        let root = source.root;
        let group = add(&mut source, root, "VBox", "group");
        let leaf = add(&mut source, group, "Label", "label");
        let second = add(&mut source, root, "Button", "second");
        source.nodes.get_mut(&leaf).unwrap().text = "复制时文本".into();
        source
            .nodes
            .get_mut(&leaf)
            .unwrap()
            .attributes
            .insert("color".into(), "#123456".into());
        let before = source.clone();
        let payload = source
            .copy_fragment(&[leaf, second, root, group, leaf], &registry, budget)
            .unwrap()
            .encode(&registry, budget)
            .unwrap();
        assert_eq!(source, before, "Copy must not modify the author document");
        let fragment = LayoutFragment::decode(&payload, &registry, budget).unwrap();
        assert_eq!(
            fragment
                .roots
                .iter()
                .map(|link| link.child)
                .collect::<Vec<_>>(),
            vec![group, second]
        );
        assert_eq!(fragment.nodes.len(), 3, "selected descendant appears once");
        source.nodes.get_mut(&leaf).unwrap().text = "later".into();
        source
            .delete_subtrees(vec![group, second], &registry, budget)
            .unwrap();
        let mut target = document("OverlayPanel");
        let parent = target.root;
        let inserted = target
            .paste_fragment(&fragment, parent, &registry, budget)
            .unwrap();
        let copied_leaf = target.nodes[&inserted[0]].children[0].child;
        assert_eq!(target.nodes[&copied_leaf].text, "复制时文本");
        assert_eq!(
            target.nodes[&copied_leaf].attributes,
            before.nodes[&leaf].attributes
        );
        assert_eq!(target.layout(copied_leaf), before.layout(leaf));
        assert_eq!(target.layout(inserted[0]), before.layout(group));
        assert_eq!(target.nodes[&inserted[1]].tag, "Button");
        assert!(
            fragment
                .nodes
                .iter()
                .all(|node| !target.nodes.contains_key(&node.id))
        );
        let first_ids: BTreeSet<_> = target.nodes.keys().copied().collect();
        let again = target
            .paste_fragment(&fragment, parent, &registry, budget)
            .unwrap();
        assert!(again.iter().all(|id| !first_ids.contains(id)));
        assert_eq!(
            target
                .nodes
                .values()
                .map(|node| &node.name)
                .collect::<BTreeSet<_>>()
                .len(),
            target.nodes.len()
        );
    }

    #[test]
    fn ui_fragment_duplicate_preserves_sibling_order_and_allocates_grid_cells() {
        let registry = WidgetFactoryRegistry::default();
        let budget = LayoutBudget::default();
        let mut doc = document("GridPanel");
        let parent = doc.root;
        let first = add(&mut doc, parent, "Label", "first");
        let second = add(&mut doc, parent, "Label", "second");
        let roots = doc
            .duplicate_subtrees(&[second, first], &registry, budget)
            .unwrap();
        assert_eq!(
            doc.nodes[&parent]
                .children
                .iter()
                .map(|link| link.child)
                .collect::<Vec<_>>(),
            vec![first, roots[0], second, roots[1]]
        );
        let cells: BTreeSet<_> = doc.nodes[&parent]
            .children
            .iter()
            .map(|link| match link.slot {
                StoredSlot::Grid { row, column, .. } => (row, column),
                _ => panic!("grid slot"),
            })
            .collect();
        assert_eq!(cells.len(), 4);
    }

    #[test]
    fn ui_fragment_dock_capacity_failure_is_atomic_for_entire_forest() {
        let registry = WidgetFactoryRegistry::default();
        let budget = LayoutBudget::default();
        let mut source = document("OverlayPanel");
        let parent = source.root;
        let first = add(&mut source, parent, "Label", "first");
        let second = add(&mut source, parent, "Label", "second");
        let fragment = source
            .copy_fragment(&[first, second], &registry, budget)
            .unwrap();
        let mut target = document("DockPanel");
        let parent = target.root;
        for i in 0..4 {
            add(&mut target, parent, "Label", &format!("occupied{i}"));
        }
        let before = target.clone();
        assert!(
            target
                .paste_fragment(&fragment, parent, &registry, budget)
                .is_err()
        );
        assert_eq!(
            target, before,
            "the first inserted root must not escape a rejected batch"
        );
    }

    #[test]
    fn ui_fragment_preserves_id_css_theme_tokens_and_rejects_destination_style_additions() {
        let registry = WidgetFactoryRegistry::default();
        let budget = LayoutBudget::default();
        let mut source = document("OverlayPanel");
        let parent = source.root;
        let leaf = add(&mut source, parent, "Label", "label");
        source.stylesheet = "#label { color: token(color.accent); font-size: 19; }".into();
        let fragment = source.copy_fragment(&[leaf], &registry, budget).unwrap();
        let mut target = document("OverlayPanel");
        let parent = target.root;
        let id = target
            .paste_fragment(&fragment, parent, &registry, budget)
            .unwrap()[0];
        assert_eq!(target.nodes[&id].attributes["color"], "token(color.accent)");
        assert_eq!(target.nodes[&id].attributes["font-size"], "19");
        assert!(
            target.stylesheet.is_empty(),
            "paste must not change existing nodes' CSS"
        );
        target.stylesheet = "Label { background: #123456; }".into();
        let before = target.clone();
        assert!(
            target
                .paste_fragment(&fragment, parent, &registry, budget)
                .is_err()
        );
        assert_eq!(target, before);
    }

    #[test]
    fn ui_fragment_rejects_bad_identity_topology_schema_and_budget() {
        let registry = WidgetFactoryRegistry::default();
        let budget = LayoutBudget::default();
        let mut source = document("OverlayPanel");
        let parent = source.root;
        let leaf = add(&mut source, parent, "Label", "label");
        assert!(source.copy_fragment(&[parent], &registry, budget).is_err());
        let fragment = source.copy_fragment(&[leaf], &registry, budget).unwrap();
        let payload = fragment.encode(&registry, budget).unwrap();
        assert!(
            LayoutFragment::decode(
                &payload,
                &registry,
                LayoutBudget {
                    max_bytes: payload.len() - 1,
                    ..budget
                }
            )
            .is_err()
        );
        let mut invalid = fragment.clone();
        invalid.schema_version = 9;
        assert!(invalid.encode(&registry, budget).is_err());
        let mut invalid = fragment.clone();
        invalid.nodes.push(invalid.nodes[0].clone());
        assert!(invalid.encode(&registry, budget).is_err());
        let mut invalid = fragment.clone();
        invalid.roots.push(invalid.roots[0]);
        assert!(invalid.encode(&registry, budget).is_err());
        let mut invalid = fragment;
        invalid.roots[0].child = parent;
        assert!(invalid.encode(&registry, budget).is_err());
    }
}
