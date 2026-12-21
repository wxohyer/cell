use super::super::authoring_effect::{Patch, Record, Segment, record_diff};
use super::*;
use cell_semantics::{SemanticRef, SemanticValue as V};
use eui::declarative::WidgetChildPolicy;
use serde_json::Value;

#[path = "clipboard.rs"]
mod clipboard;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TreePlan {
    steps: Vec<Step>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Step {
    Node {
        id: UiNodeId,
        #[serde(deserialize_with = "required_option")]
        before: Option<Box<UiLayoutNode>>,
        #[serde(deserialize_with = "required_option")]
        after: Option<Box<UiLayoutNode>>,
    },
    Edge {
        child: UiNodeId,
        #[serde(deserialize_with = "required_option")]
        before: Option<EdgePlacement>,
        #[serde(deserialize_with = "required_option")]
        after: Option<EdgePlacement>,
    },
}
fn exact<T: Serialize, U: Serialize>(a: &T, b: &U) -> Result<bool, ProjectCommandError> {
    Ok(serde_json::to_vec(a).map_err(invalid)? == serde_json::to_vec(b).map_err(invalid)?)
}
pub(super) fn node(
    root: &UiOwningWorking,
    id: UiNodeId,
) -> Result<&UiLayoutNode, ProjectCommandError> {
    root.raw_node(id)
        .ok_or_else(|| invalid("current UI node is missing"))
}
pub(super) fn identify(
    root: &UiOwningWorking,
    r: &SemanticRef,
) -> Result<UiNodeId, ProjectCommandError> {
    let id = effect::node_ref(root.asset, r)?;
    node(root, id)?;
    Ok(id)
}
fn arg<'a>(r: &'a SemanticActionRequest, k: &str) -> Result<&'a V, ProjectCommandError> {
    r.arguments
        .get(k)
        .ok_or_else(|| invalid(format!("missing {k}")))
}
fn parse_slot(v: &V) -> Result<StoredSlot, ProjectCommandError> {
    serde_json::from_value(crate::UiProjectAdapter::argument_json(v)?).map_err(invalid)
}
fn unique(root: &UiOwningWorking, base: &str, reserved: Option<&str>) -> String {
    let used = |name: &String| {
        root.names.get_key_value_borrowed(name.as_str()).is_some()
            || reserved == Some(name.as_str())
    };
    let name = base.to_owned();
    if !used(&name) {
        return name;
    }
    (2..)
        .map(|n| format!("{base}_{n}"))
        .find(|n| !used(n))
        .expect("bounded node count")
}
pub(super) fn selected(
    root: &UiOwningWorking,
    r: &SemanticActionRequest,
) -> Result<Vec<UiNodeId>, ProjectCommandError> {
    match r.arguments.get("ui.nodes") {
        None => Ok(vec![identify(root, &r.target)?]),
        Some(V::List(values)) if !values.is_empty() => values
            .iter()
            .map(|v| match v {
                V::Reference(reference) => identify(root, reference),
                _ => Err(invalid("ui.nodes requires widget references")),
            })
            .collect(),
        _ => Err(invalid("ui.nodes must be a nonempty list")),
    }
}

struct Builder<'a> {
    root: &'a UiOwningWorking,
    replay: bool,
    tree: CurrentTreeIndex,
    births: BTreeSet<UiNodeId>,
    steps: Vec<Step>,
}
impl Builder<'_> {
    fn place(
        &mut self,
        before: Option<EdgePlacement>,
        after: Option<EdgePlacement>,
    ) -> Result<(), ProjectCommandError> {
        if exact(&before, &after)? {
            return Ok(());
        }
        if let Some(b) = before {
            self.tree.detach(b);
        }
        if let Some(a) = after {
            self.tree.attach(a)?;
        }
        let child = before.or(after).expect("changed edge").link.child;
        self.steps.push(Step::Edge {
            child,
            before,
            after,
        });
        Ok(())
    }
    fn append(
        &mut self,
        parent: UiNodeId,
        child: UiNodeId,
        slot: StoredSlot,
    ) -> Result<(), ProjectCommandError> {
        let after = self.tree.at(
            parent,
            self.tree.degree(parent),
            ChildLink {
                child,
                slot,
                public_slot: None,
            },
        )?;
        self.place(None, Some(after))
    }
    fn remove(&mut self, roots: Vec<UiNodeId>) -> Result<(), ProjectCommandError> {
        let mut pending = roots;
        let mut closure = BTreeSet::new();
        while let Some(id) = pending.pop() {
            if id == self.root.root() {
                return Err(invalid("cannot delete UI root"));
            }
            if closure.insert(id) {
                pending.extend(self.tree.children(id).map(|l| l.child));
            }
        }
        // Detach every edge before deleting its parent's record. Reversing the
        // plan thus restores all node memberships before relinking the tree.
        for id in &closure {
            let old = *self
                .tree
                .placement(*id)
                .ok_or_else(|| invalid("retired UI child lacks parent"))?;
            self.place(Some(old), None)?;
        }
        for id in closure {
            let before = Box::new(node_shell(node(self.root, id)?));
            self.steps.push(Step::Node {
                id,
                before: Some(before),
                after: None,
            });
        }
        Ok(())
    }
    fn born(&mut self, node: UiLayoutNode) -> Result<(), ProjectCommandError> {
        if (self.root.nodes.get(&node.id).is_some()
            && (!self.replay || self.root.raw_node(node.id).is_some()))
            || !self.births.insert(node.id)
        {
            return Err(invalid("allocated widget identity already exists"));
        }
        self.steps.push(Step::Node {
            id: node.id,
            before: None,
            after: Some(Box::new(node)),
        });
        Ok(())
    }
    fn create(
        &mut self,
        target: UiNodeId,
        r: &SemanticActionRequest,
        replace: bool,
    ) -> Result<(), ProjectCommandError> {
        cell_ui_eui::with_author_registry(|registry| {
            self.create_in_registry(target, r, replace, registry)
        })
    }
    fn create_in_registry(
        &mut self,
        target: UiNodeId,
        r: &SemanticActionRequest,
        replace: bool,
        registry: &eui::WidgetFactoryRegistry,
    ) -> Result<(), ProjectCommandError> {
        let parent = node(self.root, target)?;
        if r.arguments
            .keys()
            .any(|k| !matches!(k.as_str(), "ui.widget_kind" | "ui.name" | "ui.slot"))
            || r.arguments
                .get("ui.name")
                .is_some_and(|v| !matches!(v, V::Text(_)))
        {
            return Err(invalid(
                "widget birth accepts only widget_kind, name and placement",
            ));
        }
        if replace {
            if r.arguments
                .keys()
                .any(|k| !matches!(k.as_str(), "ui.widget_kind" | "ui.name"))
                || r.arguments
                    .get("ui.name")
                    .is_some_and(|v| !matches!(v, V::Text(_)))
            {
                return Err(invalid("invalid content replacement arguments"));
            }
            if !matches!(
                registry.descriptor(&parent.tag).map(|d| d.child_policy),
                Some(WidgetChildPolicy::Single | WidgetChildPolicy::OptionalSingle)
            ) || registry
                .layout_descriptor(&parent.tag)
                .map(|d| d.child_slot)
                != Some(eui::declarative::SlotParentKind::None)
            {
                return Err(invalid("replacement requires a content container"));
            }
        } else if let Some(descriptor) = registry.descriptor(&parent.tag) {
            match descriptor.child_policy {
                WidgetChildPolicy::None => {
                    return Err(invalid(format!(
                        "{} is a leaf widget and cannot contain child widgets",
                        parent.tag
                    )));
                }
                WidgetChildPolicy::Single | WidgetChildPolicy::OptionalSingle
                    if self.tree.degree(target) >= 1 =>
                {
                    return Err(invalid(format!(
                        "{} accepts at most one child and already has content; use ui.widget_replace_content to replace it or create inside its child container",
                        parent.tag
                    )));
                }
                _ => {}
            }
        }
        let V::Text(kind) = arg(r, "ui.widget_kind")? else {
            return Err(invalid("ui.widget_kind requires text"));
        };
        let tag = crate::layout_document::author_widget_tag(registry, kind)
            .ok_or_else(|| invalid("widget type is not supported by the author Palette"))?;
        let fresh = blueprint_editor::behavior::author_identity::confirmed_fresh;
        let id = fresh("widget")?;
        let mut widget = UiLayoutNode::new_with_id(&tag, id);
        widget.name = match r.arguments.get("ui.name") {
            Some(V::Text(name)) => name.clone(),
            _ => unique(self.root, &tag.to_ascii_lowercase(), None),
        };
        widget.text = crate::project_adapter::default_widget_text(&tag).into();
        let content = if registry
            .descriptor(&tag)
            .is_some_and(|d| d.child_policy == WidgetChildPolicy::Single)
        {
            let mut n = UiLayoutNode::new_with_id("AnchorPanel", fresh("content")?);
            n.name = unique(self.root, "content", Some(&widget.name));
            Some(n)
        } else {
            None
        };
        let slot = if replace {
            self.remove(self.tree.children(target).map(|l| l.child).collect())?;
            StoredSlot::Content {}
        } else if let Some(v) = r.arguments.get("ui.slot") {
            parse_slot(v)?
        } else {
            self.tree.default_slot(parent)?
        };
        self.born(widget)?;
        if let Some(n) = content {
            let child = n.id;
            self.born(n)?;
            self.append(id, child, StoredSlot::Content {})?;
        }
        self.append(target, id, slot)
    }
    fn reorder(
        &mut self,
        id: UiNodeId,
        r: &SemanticActionRequest,
        reparent: bool,
    ) -> Result<(), ProjectCommandError> {
        let old = *self
            .tree
            .placement(id)
            .ok_or_else(|| invalid("root has no incoming placement"))?;
        let V::Integer(index) = arg(r, "ui.index")? else {
            return Err(invalid("ui.index requires integer"));
        };
        let index = usize::try_from(*index).map_err(invalid)?;
        let mut link = old.link;
        let mut parent = old.parent;
        if reparent {
            let V::Reference(reference) = arg(r, "ui.parent")? else {
                return Err(invalid("ui.parent requires widget reference"));
            };
            parent = identify(self.root, reference)?;
            let mut ancestor = Some(parent);
            while let Some(a) = ancestor {
                if a == id {
                    return Err(invalid("reparent would create a cycle"));
                }
                ancestor = self.tree.parent(a);
            }
            let policy = match r.arguments.get("ui.layout_policy") {
                None => "preserve",
                Some(V::Text(v)) => v,
                _ => return Err(invalid("invalid layout policy")),
            };
            link.public_slot = None;
            link.slot = match (policy, r.arguments.get("ui.slot")) {
                ("reset", None) => self.tree.default_slot(node(self.root, parent)?)?,
                ("preserve", None) => old.link.slot,
                ("explicit", Some(v)) => parse_slot(v)?,
                _ => return Err(invalid("slot requires explicit layout policy")),
            };
        }
        let mut detached = self.tree.clone();
        detached.detach(old);
        let after = detached.at(parent, index, link)?;
        self.place(Some(old), Some(after))
    }
    fn layouts(
        &mut self,
        id: UiNodeId,
        r: &SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        let mut edits = BTreeMap::new();
        match r.arguments.get("ui.edits") {
            None => {
                edits.insert(id, parse_slot(arg(r, "ui.slot")?)?);
            }
            Some(V::List(list)) if !list.is_empty() && !r.arguments.contains_key("ui.slot") => {
                for entry in list {
                    let V::Object(fields) = entry else {
                        return Err(invalid("layout edit requires an object"));
                    };
                    let Some(V::Reference(r)) = fields.get("ui.node") else {
                        return Err(invalid("layout edit requires ui.node"));
                    };
                    let slot = fields
                        .get("ui.slot")
                        .ok_or_else(|| invalid("layout edit requires ui.slot"))?;
                    if fields.len() != 2
                        || edits
                            .insert(identify(self.root, r)?, parse_slot(slot)?)
                            .is_some()
                    {
                        return Err(invalid("duplicate or malformed layout edit"));
                    }
                }
            }
            _ => {
                return Err(invalid(
                    "ui.edits must be a nonempty list exclusive with ui.slot",
                ));
            }
        }
        for (id, slot) in edits {
            let old = *self
                .tree
                .placement(id)
                .ok_or_else(|| invalid("root has no layout"))?;
            let mut after = old;
            after.link.slot = slot;
            self.place(Some(old), Some(after))?;
        }
        Ok(())
    }
}

impl TreePlan {
    /// Widgets own their outgoing edges in the paged author format.
    pub(crate) fn changed_widget_rows(&self) -> BTreeSet<UiNodeId> {
        let mut rows = BTreeSet::new();
        for step in &self.steps {
            match step {
                Step::Node { id, .. } => {
                    rows.insert(*id);
                }
                Step::Edge { before, after, .. } => {
                    rows.extend(before.iter().chain(after).map(|edge| edge.parent));
                }
            }
        }
        rows
    }

    pub(crate) fn prepare(
        root: &UiOwningWorking,
        r: &SemanticActionRequest,
    ) -> Result<Self, ProjectCommandError> {
        Self::build(root, r, false)
    }
    pub(crate) fn verify_cause(
        &self,
        root: &UiOwningWorking,
        r: &SemanticActionRequest,
    ) -> Result<(), ProjectCommandError> {
        if !exact(self, &Self::build(root, r, true)?)? {
            return Err(invalid(
                "UI tree records differ from their original confirmed cause",
            ));
        }
        Ok(())
    }
    pub(crate) fn verify_forward_membership(
        &self,
        root: &UiOwningWorking,
    ) -> Result<(), ProjectCommandError> {
        for step in &self.steps {
            match step {
                Step::Node {
                    id, before: None, ..
                } if root.nodes.get(id).is_some() => {
                    return Err(invalid("original UI Widget birth identity already known"));
                }
                Step::Node {
                    before: Some(node),
                    after: None,
                    ..
                } if node.resource_instance.is_some() => {
                    return Err(invalid(
                        "original UI tree command cannot retire a resource instance",
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }
    fn build(
        root: &UiOwningWorking,
        r: &SemanticActionRequest,
        replay: bool,
    ) -> Result<Self, ProjectCommandError> {
        let target = identify(root, &r.target)?;
        let mut values: Vec<_> = r.arguments.values().collect();
        while let Some(v) = values.pop() {
            match v {
                V::Reference(r) => {
                    identify(root, r)?;
                }
                V::List(l) => values.extend(l),
                V::Object(o) => values.extend(o.values()),
                _ => {}
            }
        }
        let mut builder = Builder {
            root,
            replay,
            tree: root.tree.clone(),
            births: BTreeSet::new(),
            steps: Vec::new(),
        };
        match r.operation.as_str() {
            "ui.widget_create" => builder.create(target, r, false)?,
            "ui.widget_paste" | "ui.widget_duplicate" => builder.copy_widgets(target, r)?,
            "ui.widget_replace_content" => builder.create(target, r, true)?,
            "ui.widget_delete" => builder.remove(selected(root, r)?)?,
            "ui.widget_reparent" => builder.reorder(target, r, true)?,
            "ui.widget_reorder" => builder.reorder(target, r, false)?,
            "ui.layout_set" => builder.layouts(target, r)?,
            _ => return Err(invalid("unknown UI tree operation")),
        }
        Ok(Self {
            steps: builder.steps,
        })
    }
    pub(crate) fn changed_parents(&self) -> BTreeSet<UiNodeId> {
        self.steps
            .iter()
            .flat_map(|s| match s {
                Step::Edge { before, after, .. } => {
                    [before.map(|e| e.parent), after.map(|e| e.parent)]
                }
                _ => [None, None],
            })
            .flatten()
            .collect()
    }
    pub(crate) fn changed_nodes(&self) -> BTreeSet<UiNodeId> {
        self.steps
            .iter()
            .filter_map(|s| match s {
                Step::Node { id, .. } => Some(*id),
                _ => None,
            })
            .collect()
    }
    pub(crate) fn removed_nodes(&self) -> BTreeSet<UiNodeId> {
        self.steps
            .iter()
            .filter_map(|s| match s {
                Step::Node {
                    id, after: None, ..
                } => Some(*id),
                _ => None,
            })
            .collect()
    }
    pub(crate) fn len(&self) -> usize {
        self.steps.len()
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
    pub(crate) fn validate_shape(&self) -> Result<(), ProjectCommandError> {
        let mut nodes = BTreeSet::new();
        let mut edges = BTreeSet::new();
        for step in &self.steps {
            match step {
                Step::Node { id, before, after } => {
                    if before.is_some() == after.is_some()
                        || !nodes.insert(*id)
                        || before
                            .iter()
                            .chain(after)
                            .any(|n| n.id != *id || !n.children.is_empty())
                    {
                        return Err(invalid("invalid UI tree node membership step"));
                    }
                }
                Step::Edge {
                    child,
                    before,
                    after,
                } => {
                    if exact(before, after)?
                        || !edges.insert(*child)
                        || before.iter().chain(after).any(|e| {
                            e.link.child != *child
                                || e.parent == *child
                                || e.previous == Some(*child)
                                || e.next == Some(*child)
                                || (e.previous.is_some() && e.previous == e.next)
                                || !e.link.slot.is_finite()
                        })
                    {
                        return Err(invalid("invalid UI child edge step"));
                    }
                }
            }
        }
        Ok(())
    }
    pub(crate) fn diff(
        &self,
        asset: AssetId,
    ) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
        let mut patches = Vec::with_capacity(self.steps.len());
        fn record(value: Option<Value>) -> Record {
            match value {
                None => Record::Missing,
                Some(value) => Record::Present { value },
            }
        }
        for step in &self.steps {
            let (address, before, after) = match step {
                Step::Node { id, before, after } => {
                    let image = |n: &Option<Box<UiLayoutNode>>| {
                        n.as_deref()
                            .map(crate::author_codec::node_value)
                            .transpose()
                            .map_err(invalid)
                    };
                    (Segment::Node(*id), image(before)?, image(after)?)
                }
                Step::Edge {
                    child,
                    before,
                    after,
                } => {
                    let image = |e: &Option<EdgePlacement>| {
                        e.as_ref()
                            .map(serde_json::to_value)
                            .transpose()
                            .map_err(invalid)
                    };
                    (Segment::Child(*child), image(before)?, image(after)?)
                }
            };
            patches.push(Patch {
                path: vec![Segment::Key("nodes".into()), address],
                before: record(before),
                after: record(after),
            });
        }
        record_diff(asset, &patches)
    }
}

/// One link printed at indent 8. First membership also changes the empty
/// array's closing bracket from inline to its own six-space-indented line.
fn link_bytes(link: ChildLink, first: bool) -> Result<usize, ProjectCommandError> {
    let body = serde_json::to_vec_pretty(&link).map_err(invalid)?;
    Ok(body.len() + 8 * body.iter().filter(|&&b| b == b'\n').count() + if first { 16 } else { 10 })
}
impl TreePlan {
    pub(crate) fn apply(
        &self,
        root: &UiOwningWorking,
        reverse: bool,
    ) -> Result<UiOwningWorking, ProjectCommandError> {
        self.validate_shape()?;
        let mut next = root.clone();
        let mut nodes = BTreeMap::new();
        let mut incoming = BTreeSet::new();
        let mut moved = BTreeSet::new();
        for index in 0..self.steps.len() {
            let step = &self.steps[if reverse {
                self.steps.len() - 1 - index
            } else {
                index
            }];
            match step {
                Step::Node { id, before, after } => {
                    let (old, new) = if reverse {
                        (after, before)
                    } else {
                        (before, after)
                    };
                    if *id == root.root()
                        || !exact(&root.raw_node(*id).map(node_shell), &old.as_deref())?
                    {
                        return Err(invalid("UI node membership before-image differs"));
                    }
                    nodes.insert(*id, new.as_deref().cloned());
                }
                Step::Edge {
                    child,
                    before,
                    after,
                } => {
                    let (old, new) = if reverse {
                        (after, before)
                    } else {
                        (before, after)
                    };
                    if *child == root.root() || !exact(&next.tree.placement(*child), &old.as_ref())?
                    {
                        return Err(invalid("UI edge exact source or sibling anchors differ"));
                    }
                    if let Some(e) = old {
                        let bytes = link_bytes(e.link, next.tree.degree(e.parent) == 1)?;
                        next.ui_bytes = next
                            .ui_bytes
                            .checked_sub(bytes)
                            .ok_or_else(|| invalid("invalid UI edge size"))?;
                        next.tree.transfer(*e, false);
                        next.tree.detach(*e);
                    }
                    if let Some(e) = new {
                        let bytes = link_bytes(e.link, next.tree.degree(e.parent) == 0)?;
                        next.ui_bytes = next
                            .ui_bytes
                            .checked_add(bytes)
                            .ok_or_else(|| budget("UI edge size overflow"))?;
                        next.tree.attach(*e)?;
                        next.tree.transfer(*e, true);
                        incoming.insert(*child);
                        if old.is_none_or(|b| b.parent != e.parent) {
                            moved.insert(*child);
                        }
                    }
                }
            }
        }
        next.install_node_changes(&nodes)?;
        let mut validate = self.changed_parents();
        for (id, image) in &nodes {
            if image.is_none() {
                if next.tree.degree(*id) > 0 || next.tree.placement(*id).is_some() {
                    return Err(invalid("retired UI node still has live links"));
                }
                next.tree.retire_parent(*id);
            } else if next.tree.placement(*id).is_none() {
                return Err(invalid("new UI node lacks incoming edge"));
            }
            validate.insert(*id);
        }
        let mut outgoing: BTreeMap<UiNodeId, Vec<ChildLink>> = BTreeMap::new();
        for id in incoming {
            let edge = next.tree.placement(id).expect("installed edge");
            if Cell::of(edge.link.slot)
                .is_some_and(|cell| next.tree.occupied.get(&(edge.parent, cell)) != Some(&1))
            {
                return Err(invalid("Grid cell or Dock region already occupied"));
            }
            outgoing.entry(edge.parent).or_default().push(edge.link);
            validate.insert(id);
        }
        cell_ui_eui::with_author_registry(|registry| -> Result<(), ProjectCommandError> {
            for id in validate {
                let Some(node) = next.raw_node(id) else {
                    continue;
                };
                let local = cell_ui_eui::lowering::validate_local_authoring_links(
                    node,
                    next.tree.degree(id),
                    outgoing.get(&id).map_or(&[], Vec::as_slice),
                    next.rendered_incoming(id),
                    &next.styles,
                    registry,
                    |child| next.raw_node(child),
                )
                .map_err(validation_error)?;
                if !local {
                    return Err(ProjectCommandError::new(
                        cell_project::ProjectErrorCode::Unsupported,
                        "affected UI factory requires admitted complete author validation",
                    ));
                }
            }
            Ok(())
        })?;
        for slot in next.base.public_slots.values() {
            let target = node(&next, slot.target)?;
            if slot.cardinality == cell_ui::UiSlotCardinality::Single {
                if next.tree.degree(target.id) != 1 {
                    return Err(invalid("Single public Slot requires default child"));
                }
                let child = node(
                    &next,
                    next.tree
                        .children(target.id)
                        .next()
                        .expect("checked count")
                        .child,
                )?;
                if !matches!(child.tag.as_str(), "AnchorPanel" | "OverlayPanel")
                    || child.resource_instance.is_some()
                    || !child.text.is_empty()
                    || !child.attributes.is_empty()
                    || next.tree.degree(child.id) != 0
                {
                    return Err(invalid(
                        "public Slot default content must be an empty panel",
                    ));
                }
            }
        }
        for id in &moved {
            let mut depth = 0usize;
            let mut render_depth = 0usize;
            let mut in_part = true;
            let mut ancestor = *id;
            let mut covered = false;
            while let Some(edge) = next.tree.placement(ancestor) {
                depth += 1;
                let parent = node(&next, edge.parent)?;
                in_part &= parent.resource_instance.is_none();
                if in_part {
                    render_depth += 1
                        + usize::from(!parent.visible)
                        + usize::from(matches!(edge.link.slot, StoredSlot::Dock { .. }));
                }
                if depth > LayoutBudget::default().max_depth {
                    return Err(invalid("UI depth budget or cycle"));
                }
                ancestor = edge.parent;
                covered |= moved.contains(&ancestor);
            }
            if ancestor != next.root() {
                return Err(invalid("UI orphan subtree"));
            }
            if !covered {
                let mut stack = vec![(*id, depth, render_depth)];
                while let Some((id, d, r)) = stack.pop() {
                    let hidden = usize::from(!node(&next, id)?.visible);
                    if d > LayoutBudget::default().max_depth
                        || r + hidden > LayoutBudget::default().max_depth
                    {
                        return Err(invalid("UI subtree exceeds layout depth"));
                    }
                    stack.extend(next.tree.children(id).map(|l| {
                        (
                            l.child,
                            d + 1,
                            if node(&next, id).is_ok_and(|n| n.resource_instance.is_some()) {
                                0
                            } else {
                                r + 1
                                    + hidden
                                    + usize::from(matches!(l.slot, StoredSlot::Dock { .. }))
                            },
                        )
                    }));
                }
            }
        }
        for parent in self.changed_parents() {
            next.validate_part_count(parent)?;
        }
        Ok(next)
    }
}
