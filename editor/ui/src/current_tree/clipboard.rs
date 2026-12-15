//! Clipboard plans contain only widget births and their incoming links. The
//! original request and Project birth context reproduce both on history replay.
use super::*;
use crate::layout_document::{LayoutFragment, validate_slot_parent};
use eui::{StyleSheet, WidgetFactoryRegistry};

fn unsupported() -> ProjectCommandError {
    ProjectCommandError::new(
        cell_project::ProjectErrorCode::Unsupported,
        "copying UI resources, public slots or behavior bindings requires a resource transaction",
    )
}

struct Forest {
    roots: Vec<ChildLink>,
    nodes: Vec<UiLayoutNode>,
    styles: Option<Arc<StyleSheet>>,
}

impl Forest {
    fn from_clipboard(
        payload: &str,
        registry: &WidgetFactoryRegistry,
    ) -> Result<Self, ProjectCommandError> {
        let fragment = LayoutFragment::decode(payload, registry, LayoutBudget::default())
            .map_err(validation_error)?;
        if !fragment.public_slots.is_empty() {
            return Err(unsupported());
        }
        Ok(Self {
            roots: fragment.roots,
            nodes: fragment.nodes,
            styles: Some(Arc::new(
                StyleSheet::parse(&fragment.stylesheet).map_err(validation_error)?,
            )),
        })
    }

    fn from_selection(
        root: &UiOwningWorking,
        selection: Vec<UiNodeId>,
        preserve_style: bool,
    ) -> Result<Self, ProjectCommandError> {
        let selected: BTreeSet<_> = selection
            .into_iter()
            .filter(|&id| id != root.root())
            .collect();
        if selected.is_empty() {
            return Err(invalid("select at least one non-root widget to copy"));
        }
        // Visit only the paths to selected roots, in sibling order. Descendants
        // of another selected widget enter the forest through that widget once.
        let mut paths = selected.clone();
        for &id in &selected {
            let mut child = id;
            while let Some(parent) = root.tree.parent(child) {
                if !paths.insert(parent) {
                    break;
                }
                child = parent;
            }
        }
        let mut pending = vec![root.root()];
        let mut roots = Vec::new();
        let mut nodes = Vec::new();
        while let Some(id) = pending.pop() {
            if !selected.contains(&id) {
                let start = pending.len();
                pending.extend(
                    root.tree
                        .children(id)
                        .map(|l| l.child)
                        .filter(|c| paths.contains(c)),
                );
                pending[start..].reverse();
                continue;
            }
            let edge = root
                .tree
                .placement(id)
                .ok_or_else(|| invalid("missing copy source placement"))?;
            roots.push(edge.link);
            let mut subtree = vec![id];
            while let Some(child) = subtree.pop() {
                if root
                    .attachment
                    .as_ref()
                    .is_some_and(|a| a.bindings_for_target(child.into_raw()).next().is_some())
                {
                    return Err(unsupported());
                }
                root.curves.for_target(child, |_| Err(unsupported()))?;
                let current = root
                    .raw_or_project(child)
                    .ok_or_else(|| invalid("missing copied widget"))?;
                subtree.extend(current.children.iter().rev().map(|link| link.child));
                nodes.push(current.into_owned());
            }
        }
        if !root.base.public_slots.is_empty() {
            let copied: BTreeSet<_> = nodes.iter().map(|n| n.id).collect();
            if root
                .base
                .public_slots
                .values()
                .any(|slot| copied.contains(&slot.target))
            {
                return Err(unsupported());
            }
        }
        Ok(Self {
            roots,
            nodes,
            styles: preserve_style.then(|| root.styles.clone()),
        })
    }
}

fn duplicate_selection(
    root: &UiOwningWorking,
    request: &SemanticActionRequest,
    slots: &mut BTreeMap<UiNodeId, StoredSlot>,
) -> Result<Vec<UiNodeId>, ProjectCommandError> {
    if request.arguments.len() > 1 {
        return Err(invalid("ui.nodes and ui.edits are mutually exclusive"));
    }
    if request.arguments.is_empty() || request.arguments.contains_key("ui.nodes") {
        return selected(root, request);
    }
    let V::List(edits) = arg(request, "ui.edits")? else {
        return Err(invalid("ui.edits requires a list"));
    };
    for edit in edits {
        let V::Object(fields) = edit else {
            return Err(invalid("invalid UI copy edit"));
        };
        let (Some(V::Reference(reference)), Some(slot), 2) =
            (fields.get("ui.node"), fields.get("ui.slot"), fields.len())
        else {
            return Err(invalid("each copy edit requires only ui.node and ui.slot"));
        };
        let id = identify(root, reference)?;
        if slots.insert(id, parse_slot(slot)?).is_some() {
            return Err(invalid("duplicate ui.node in copy edits"));
        }
    }
    Ok(slots.keys().copied().collect())
}

impl Builder<'_> {
    pub(super) fn copy_widgets(
        &mut self,
        target: UiNodeId,
        request: &SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        cell_ui_eui::with_author_registry(|registry| {
            let mut slots = BTreeMap::new();
            let paste = request.operation.as_str() == "ui.widget_paste";
            let forest = if paste {
                match (
                    request.arguments.len(),
                    request.arguments.get("ui.fragment"),
                    request.arguments.get("ui.source"),
                ) {
                    (1, Some(V::Text(payload)), None) => Forest::from_clipboard(payload, registry)?,
                    (1, None, Some(V::Reference(source))) => Forest::from_selection(
                        self.root,
                        vec![identify(self.root, source)?],
                        false,
                    )?,
                    _ => {
                        return Err(invalid(
                            "paste requires exactly one fragment or source reference",
                        ));
                    }
                }
            } else {
                let selection = duplicate_selection(self.root, request, &mut slots)?;
                Forest::from_selection(self.root, selection, true)?
            };
            if forest.nodes.len()
                > LayoutBudget::default()
                    .max_nodes
                    .saturating_sub(self.root.live_nodes)
            {
                return Err(budget("copy exceeds UI node limit"));
            }

            let mut ids = BTreeMap::new();
            for n in &forest.nodes {
                let id = blueprint_editor::behavior::author_identity::confirmed_fresh::<UiNodeId>(
                    "widget",
                )?;
                ids.insert(n.id, id);
            }
            let mapped = |id: UiNodeId| {
                ids.get(&id)
                    .copied()
                    .ok_or_else(|| invalid("copy contains a foreign child"))
            };
            let mut names = BTreeSet::new();
            let mut links = Vec::new();
            let mut tags = BTreeMap::new();
            for mut n in forest.nodes {
                if n.resource_instance.is_some() {
                    return Err(unsupported());
                }
                let source_id = n.id;
                n.id = mapped(source_id)?;
                if ids.contains_key(&n.id) {
                    return Err(invalid("copy would reuse a source identity"));
                }
                let base = format!("{}_copy", n.name);
                let mut name = base.clone();
                let mut suffix = 2;
                while self
                    .root
                    .names
                    .get_key_value_borrowed(name.as_str())
                    .is_some()
                    || !names.insert(name.clone())
                {
                    name = format!("{base}_{suffix}");
                    suffix += 1;
                }
                if let Some(styles) = &forest.styles {
                    LayoutFragment::apply_copy_style(&mut n, name, styles, &self.root.styles)
                        .map_err(validation_error)?;
                } else {
                    n.name = name;
                }
                if n.attributes.keys().any(|key| {
                    effect::is_source_field(key)
                        || crate::layout_document::bypass_attribute_for(&n.tag, key)
                }) {
                    return Err(unsupported());
                }
                tags.insert(source_id, n.tag.clone());
                for link in std::mem::take(&mut n.children) {
                    if link.public_slot.is_some() {
                        return Err(unsupported());
                    }
                    links.push((n.id, mapped(link.child)?, link.slot));
                }
                self.born(n)?;
            }
            for (parent, child, slot) in links {
                self.append(parent, child, slot)?;
            }
            for original in forest.roots {
                if original.public_slot.is_some() {
                    return Err(unsupported());
                }
                let source = original.child;
                let child = mapped(source)?;
                let parent_id = if paste {
                    target
                } else {
                    self.tree
                        .parent(source)
                        .ok_or_else(|| invalid("missing duplicate parent"))?
                };
                let parent = node(self.root, parent_id)?;
                if parent.resource_instance.is_some() {
                    return Err(unsupported());
                }
                let tag = &tags[&source];
                // A selected descendant keeps its original internal slot when its
                // ancestor is also selected. Only roots receive the drag offset.
                let slot = if let Some(slot) = slots.get(&source).copied() {
                    validate_slot_parent(registry, &parent.tag, tag, slot)
                        .map_err(validation_error)?;
                    slot
                } else if forest.styles.is_none() {
                    self.tree.default_slot(parent)?
                } else {
                    LayoutFragment::adapt_slot(registry, &parent.tag, tag, original.slot, || {
                        self.tree.default_slot(parent)
                    })?
                };
                if paste {
                    self.append(parent_id, child, slot)?;
                } else {
                    let edge = self
                        .tree
                        .placement(source)
                        .ok_or_else(|| invalid("missing duplicate source"))?;
                    self.place(
                        None,
                        Some(EdgePlacement {
                            parent: parent_id,
                            previous: Some(source),
                            next: edge.next,
                            link: ChildLink {
                                child,
                                slot,
                                public_slot: None,
                            },
                        }),
                    )?;
                }
            }
            Ok(())
        })
    }
}

impl TreePlan {
    pub(crate) fn validate_copy_shape(&self) -> Result<(), ProjectCommandError> {
        let mut born = BTreeSet::new();
        let mut linked = BTreeSet::new();
        for step in &self.steps {
            match step {
                Step::Node {
                    id,
                    before: None,
                    after: Some(n),
                } if n.resource_instance.is_none() => {
                    born.insert(*id);
                }
                Step::Edge {
                    child,
                    before: None,
                    after: Some(e),
                } if e.link.public_slot.is_none() => {
                    linked.insert(*child);
                }
                _ => return Err(invalid("UI copy can only add local widgets and links")),
            }
        }
        if born.is_empty() || born != linked {
            return Err(invalid("copied widgets and incoming links differ"));
        }
        Ok(())
    }
}
