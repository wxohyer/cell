//! Authorized read projections of the immutable UI author root.
use super::*;
use cell_semantics::{SemanticQuery, SemanticSnapshot};
#[path = "current_query_cost.rs"]
mod cost;
impl UiOwningWorking {
    pub(crate) fn page_shell(&self) -> crate::paged_author::UiPagedAuthorShell {
        crate::paged_author::UiPagedAuthorShell {
            title: self.base.title.clone(),
            root: self.root(),
            stylesheet: self.stylesheet().to_owned(),
            public_slots: self.base.public_slots.clone(),
            plot_curves: self.curves.iter().cloned().collect(),
            property_bindings: self.bindings.iter().cloned().collect(),
        }
    }

    pub(crate) fn page_attachment(
        &self,
    ) -> Option<
        blueprint_definition::BehaviorAttachment<
            crate::behavior::UiBehaviorResource,
            crate::behavior::UiBehaviorTarget,
        >,
    > {
        self.attachment.as_ref().map(AttachmentRoot::materialize)
    }

    pub(crate) fn project_layout(&self) -> LayoutDocument {
        record_work(|s| s.materializations += 1);
        LayoutDocument {
            title: self.base.title.clone(),
            schema_id: self.base.schema_id.clone(),
            schema_version: self.base.schema_version,
            root: self.root(),
            stylesheet: self.stylesheet().to_owned(),
            public_slots: self.base.public_slots.clone(),
            plot_curves: self.curves.iter().cloned().collect(),
            property_bindings: self.bindings.iter().cloned().collect(),
            nodes: self
                .nodes
                .iter()
                .filter_map(|(id, _)| {
                    self.raw_node(*id)
                        .map(|node| (*id, self.tree.borrow_or_project(node).into_owned()))
                })
                .collect(),
            attachment: self.attachment.as_ref().map(AttachmentRoot::materialize),
        }
    }
}
impl UiWorkingLayout {
    /// Explicit full layout projection for an authorized GUI rebuild. A single
    /// typed traversal preserves all author fields and the accepted Definition.
    pub fn layout_projection(&self) -> LayoutDocument {
        self.state.project_layout()
    }
}

type Page = (SemanticSnapshot, usize);
type Projection = cell_project::ProjectDomainProjection;

pub(crate) struct CurrentQueryPageRequest<'a> {
    pub adapter: &'a crate::UiProjectAdapter,
    pub project: db::ProjectId,
    pub asset: AssetId,
    pub revision: u64,
    pub query: &'a SemanticQuery,
    pub offset: usize,
    pub limit: usize,
    pub projection: Option<&'a Projection>,
}

fn fee(
    work: u64,
    stage: u64,
    budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
) -> Result<(), ProjectCommandError> {
    budget.reserve(work, stage, stage)
}
fn simple_projection(projection: Option<&Projection>) -> Option<&Projection> {
    projection.filter(|p| {
        !p.include_affordances
            && p.properties.as_ref().is_some_and(|keys| {
                keys.iter()
                    .all(|k| matches!(k.as_str(), "ui.name" | "ui.visible" | "ui.tag" | "ui.text"))
            })
    })
}
impl UiOwningWorking {
    fn basic_row(&self, node: &UiLayoutNode, p: &Projection) -> cell_semantics::SemanticNode {
        use cell_semantics::*;
        let reference = crate::widget_ref(self.asset, node.id);
        let mut properties = BTreeMap::new();
        for key in p.properties.as_ref().expect("simple column projection") {
            let value = match key.as_str() {
                "ui.name" => SemanticValue::Text(node.name.clone()),
                "ui.visible" => SemanticValue::Bool(node.visible),
                "ui.text" => SemanticValue::Text(node.text.clone()),
                "ui.tag" => SemanticValue::Text(node.tag.clone()),
                _ => unreachable!("checked basic field"),
            };
            properties.insert(
                key.clone(),
                SemanticProperty {
                    value,
                    mutable: true,
                    sensitive: false,
                },
            );
        }
        let relations = if p.include_relations {
            self.tree
                .parent(node.id)
                .into_iter()
                .map(|id| SemanticRelation {
                    kind: "semantic.contained_by".parse().unwrap(),
                    source: reference.clone(),
                    target: crate::widget_ref(self.asset, id),
                    label: None,
                })
                .collect()
        } else {
            vec![]
        };
        SemanticNode {
            kind: "ui.widget.layout".parse().unwrap(),
            label: node.name.clone(),
            description: p.include_description.then(|| node.tag.clone()),
            state: SemanticState {
                enabled: node.visible,
                ..Default::default()
            },
            properties,
            relations,
            affordances: vec![],
            origin: p.include_origin.then(|| SemanticOrigin {
                source_kind: "ui.editor_widget".parse().unwrap(),
                document: Some(self.asset.into_raw()),
                path: Some(format!("ui/widget/{}", node.id)),
                span: None,
            }),
            reference,
        }
    }
    fn widget_read(
        &self,
        node: &UiLayoutNode,
        p: Option<&Projection>,
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<cell_semantics::SemanticNode, ProjectCommandError> {
        if let Some(simple_proj) = simple_projection(p) {
            let keys = simple_proj.properties.as_ref().expect("simple projection");
            let strings = (node.name.len()
                + node.tag.len()
                + if keys.contains("ui.text") {
                    node.text.len()
                } else {
                    0
                }) as u64;
            fee(4096 + strings * 8, 4096 + strings * 8, budget)?;
            return Ok(self.basic_row(node, simple_proj));
        }
        let (bill, _returned) = cost::rich_widget(self, node)?;
        budget.reserve(bill.work_units, bill.staged_bytes, bill.resident_bytes)?;
        let row = self.tree.borrow_or_project(node);
        let place = self.tree.placement(node.id);
        // Only a Plot's "remove curve" affordance and the owner's complete
        // curve field need curve records. Other widgets read no sibling curve.
        let curves = if node.id == self.root() || node.tag == "Plot" {
            self.curves
                .iter()
                .filter(|c| node.id == self.root() || c.target == node.id)
                .cloned()
                .collect()
        } else {
            vec![]
        };
        cell_ui_eui::with_author_registry(|registry| {
            crate::project_adapter::widget_row(
                self.asset,
                &self.base,
                &row,
                self.stylesheet(),
                &curves,
                place.and_then(|e| self.raw_node(e.parent)),
                place.map(|e| &e.link.slot),
                true,
                registry,
            )
        })
    }
    fn full_query_page(
        &self,
        adapter: &crate::UiProjectAdapter,
        project: db::ProjectId,
        revision: u64,
        q: &SemanticQuery,
        offset: usize,
        limit: usize,
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<Page, ProjectCommandError> {
        let projected = cost::complete_layout(self, budget)?;
        let mut rows =
            adapter.query_layout_document(project, self.asset, revision, &projected, self)?;
        cell_project::filter_domain_snapshot(&mut rows, q)?;
        let total = rows.nodes.len();
        rows.nodes = rows.nodes.into_iter().skip(offset).take(limit).collect();
        Ok((rows, total))
    }
    pub(crate) fn current_query_page(
        &self,
        req: CurrentQueryPageRequest<'_>,
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<Option<Page>, ProjectCommandError> {
        let CurrentQueryPageRequest {
            adapter,
            project,
            asset,
            revision,
            query,
            offset,
            limit,
            projection: p,
        } = req;
        if asset != self.asset || !self.references.is_empty() {
            return Ok(None);
        }
        let mut snapshot = SemanticSnapshot::new("cell.ui".parse().unwrap(), revision);
        if p.is_some_and(|p| p.schema_only) {
            return Ok(Some((snapshot, 0)));
        }
        // The empty behavior owner has no descendants. An explicitly scoped
        // query can discover its full row without constructing a layout or
        // the unrelated widget hierarchy. Check the complete owner address.
        if self.attachment.is_none()
            && let Some(reference) = &query.scope
            && reference.kind.as_str() == "behavior.owner"
        {
            let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
                &reference.identity
            else {
                return Err(cost::invalid_scope());
            };
            if *document != asset.into_raw() || path.as_str() != "behavior" {
                return Err(cost::invalid_scope());
            }
            let matched = cost::owner_matches(query);
            if matched && offset == 0 && limit > 0 {
                cost::append_empty_owner(self, revision, &mut snapshot, budget)?;
            }
            return Ok(Some((snapshot, usize::from(matched))));
        }
        let scope = match &query.scope {
            Some(r) if r.kind.as_str() == "ui.widget" => {
                let id = effect::node_ref(self.asset, r).map_err(|_| {
                    ProjectCommandError::new(
                        cell_project::ProjectErrorCode::InvalidTarget,
                        "UI query scope differs from this asset",
                    )
                })?;
                if self.raw_node(id).is_none() {
                    return Err(ProjectCommandError::new(
                        cell_project::ProjectErrorCode::InvalidTarget,
                        "UI widget is not in the current author root",
                    ));
                }
                Some(id)
            }
            Some(_) => {
                return self
                    .full_query_page(adapter, project, revision, query, offset, limit, budget)
                    .map(Some);
            }
            None => None,
        };
        let widget_only =
            query.kinds.len() == 1 && query.kinds.iter().all(|k| k.as_str() == "ui.widget.layout");
        let allow_widgets =
            query.kinds.is_empty() || query.kinds.iter().any(|k| k.as_str() == "ui.widget.layout");
        let lone = scope.is_some() && !query.include_descendants;
        let full = !widget_only
            && !lone
            && (scope.is_none() && self.attachment.is_some()
                || (scope.is_none() || scope == Some(self.root()))
                    && !self.base.public_slots.is_empty());
        if full {
            return self
                .full_query_page(adapter, project, revision, query, offset, limit, budget)
                .map(Some);
        }
        // Behavior's owner kind sorts before widget references. Counting an
        // out-of-page or filtered owner never allocates its ABI inventory.
        let owner = scope.is_none() && !lone && !widget_only && cost::owner_matches(query);
        let prefix = usize::from(owner);
        if owner && offset == 0 && limit > 0 {
            cost::append_empty_owner(self, revision, &mut snapshot, budget)?;
        }
        let mut total = prefix;
        if allow_widgets {
            let mut page = Vec::new();
            if lone {
                total += 1;
                if offset == 0 {
                    page.push(scope.expect("single widget scope"));
                }
            } else {
                // Reserve a page of identities before extending it. General
                // subtree filters may walk each candidate's ancestor chain.
                let n = self.nodes.len() as u64;
                let page_count = self.live_nodes.min(limit);
                let work = (n + 1)
                    * (1 + self.nodes.height() as u64)
                    * if scope.is_some() { 256 } else { 4 };
                fee(
                    work + page_count as u64 * 64,
                    512 + page_count as u64 * 64,
                    budget,
                )?;
                for (id, image) in self.nodes.iter() {
                    if matches!(image, UiNodeImage::Retired) {
                        continue;
                    }
                    if let Some(scope) = scope
                        && !std::iter::successors(Some(*id), |&n| self.tree.parent(n))
                            .any(|n| n == scope)
                    {
                        continue;
                    }
                    if total >= offset && snapshot.nodes.len() + page.len() < limit {
                        page.push(*id);
                    }
                    total += 1;
                    if scope.is_none() && snapshot.nodes.len() + page.len() == limit {
                        break;
                    }
                }
                if scope.is_none() {
                    total = prefix + self.live_nodes;
                }
            }
            if simple_projection(p).is_none()
                && (self.attachment.is_some() || self.base.attachment.is_some())
                && page.iter().any(|id| {
                    *id == self.root() || self.raw_node(*id).is_some_and(|n| n.tag == "Plot")
                })
            {
                return self
                    .full_query_page(adapter, project, revision, query, offset, limit, budget)
                    .map(Some);
            }
            for id in page {
                snapshot.nodes.push(self.widget_read(
                    self.raw_node(id).expect("live widget"),
                    p,
                    budget,
                )?);
            }
        }
        crate::project_adapter::bound_ui_query_projections(&mut snapshot)?;
        Ok(Some((snapshot, total)))
    }
}

/// A disposable view update proven against the previous projection and the
/// authorized current root. Publishing this object never mutates the project.
pub struct UiLayoutReadPatch {
    rows: BTreeMap<UiNodeId, Option<UiLayoutNode>>,
    style: Option<String>,
    properties: bool,
}
impl UiLayoutReadPatch {
    pub fn property_rows(&self) -> Option<impl Iterator<Item = &UiLayoutNode>> {
        self.properties
            .then(|| self.rows.values().filter_map(Option::as_ref))
    }
    pub fn apply(self, document: &mut LayoutDocument) {
        for (id, row) in self.rows {
            match row {
                Some(n) => {
                    document.nodes.insert(id, n);
                }
                None => {
                    document.nodes.remove(&id);
                }
            }
        }
        if let Some(style) = self.style {
            document.stylesheet = style;
        }
    }
}
impl UiWorkingLayout {
    pub fn created_widget_record(
        asset: AssetId,
        c: &cell_semantics::SemanticChange,
    ) -> Option<UiNodeId> {
        receipt::created_ui_widget(asset, c)
    }
}
mod receipt {
    use super::*;
    use authoring_effect::{Record, Segment};
    use cell_semantics::{SemanticChange, SemanticIdentity, SemanticValue as V};
    use current_tree::EdgePlacement;
    use serde::Deserialize;
    use serde_json::Value;

    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Witness {
        path: Vec<Segment>,
        record: Record,
    }
    fn parse(
        asset: AssetId,
        c: &SemanticChange,
    ) -> Option<(Vec<Segment>, Option<Value>, Option<Value>)> {
        let SemanticChange::PropertyChanged {
            target,
            property,
            before: Some(V::Text(b)),
            after: Some(V::Text(a)),
        } = c
        else {
            return None;
        };
        let SemanticIdentity::DocumentPath { document, path } = &target.identity else {
            return None;
        };
        if *document != asset.into_raw()
            || target.kind.as_str() != "ui.authoring_record"
            || property.as_str() != "ui.authoring_record"
        {
            return None;
        }
        if b.len().checked_add(a.len())? > MAX_STRUCTURE_DIFF_BYTES {
            return None;
        }
        let b: Witness = serde_json::from_str(b).ok()?;
        let a: Witness = serde_json::from_str(a).ok()?;
        if b.path != a.path
            || format!(
                "ui/authoring-records/{}",
                db::BlobId::for_bytes(&serde_json::to_vec(&b.path).ok()?).hex()
            ) != path.as_str()
        {
            return None;
        }
        let value = |v| match v {
            Record::Missing => None,
            Record::Present { value } => Some(value),
        };
        Some((b.path, value(b.record), value(a.record)))
    }
    pub fn created_ui_widget(asset: AssetId, c: &SemanticChange) -> Option<UiNodeId> {
        let (path, None, Some(v)) = parse(asset, c)? else {
            return None;
        };
        let [Segment::Key(nodes), Segment::Node(id)] = path.as_slice() else {
            return None;
        };
        (nodes == "nodes"
            && serde_json::from_value::<UiNodeId>(v.get("id")?.clone()).ok() == Some(*id))
        .then_some(*id)
    }
    fn exact<T: serde::Serialize>(a: &T, b: &T) -> bool {
        serde_json::to_vec(a)
            .ok()
            .is_some_and(|v| serde_json::to_vec(b).ok() == Some(v))
    }
    fn row<'a>(
        rows: &'a mut BTreeMap<UiNodeId, Option<UiLayoutNode>>,
        previous: &LayoutDocument,
        id: UiNodeId,
    ) -> Option<&'a mut UiLayoutNode> {
        rows.entry(id)
            .or_insert_with(|| previous.nodes.get(&id).cloned())
            .as_mut()
    }
    impl UiWorkingLayout {
        pub fn layout_read_patch(
            &self,
            previous: &LayoutDocument,
            diff: &SemanticDiff,
        ) -> Option<UiLayoutReadPatch> {
            if diff.changes.is_empty() || previous.root != self.root() {
                return None;
            }
            let mut rows = BTreeMap::new();
            let mut style = None;
            let mut properties = true;
            let mut seen = BTreeSet::new();
            for change in &diff.changes {
                let (path, b, a) = parse(self.state.asset, change)?;
                if !seen.insert(path.clone()) {
                    return None;
                }
                match path.as_slice() {
                    [Segment::Key(s)] if s == "stylesheet" => {
                        properties = false;
                        if b.as_ref()?.as_str()? != previous.stylesheet
                            || a.as_ref()?.as_str()? != self.stylesheet()
                        {
                            return None;
                        }
                        style = Some(self.stylesheet().to_owned());
                    }
                    [Segment::Key(root), Segment::Node(id)] if root == "nodes" => {
                        properties = false;
                        let old = rows
                            .entry(*id)
                            .or_insert_with(|| previous.nodes.get(id).cloned());
                        if !exact(
                            &old.as_ref()
                                .map(crate::author_codec::node_value)
                                .transpose()
                                .ok()?,
                            &b,
                        ) {
                            return None;
                        }
                        *old = match a {
                            None => None,
                            Some(value) => {
                                let n = current_tree::node_shell(self.state.raw_node(*id)?);
                                if !exact(&crate::author_codec::node_value(&n).ok()?, &value) {
                                    return None;
                                }
                                Some(n)
                            }
                        };
                    }
                    [Segment::Key(root), Segment::Child(child)] if root == "nodes" => {
                        let old: Option<EdgePlacement> = b
                            .as_ref()
                            .map(EdgePlacement::deserialize)
                            .transpose()
                            .ok()?;
                        let new: Option<EdgePlacement> = a
                            .as_ref()
                            .map(EdgePlacement::deserialize)
                            .transpose()
                            .ok()?;
                        properties &= old.as_ref().zip(new.as_ref()).is_some_and(|(old, new)| {
                            old.parent == new.parent
                                && old.previous == new.previous
                                && old.next == new.next
                                && old.link.child == *child
                                && new.link.child == *child
                                && old.link.public_slot == new.link.public_slot
                        });
                        // A new incoming edge exists only for a newly born
                        // widget. Omitting the old parent of a live widget
                        // would otherwise leave a duplicate child in the view.
                        if b.is_none() && previous.nodes.contains_key(child)
                            || a.is_none() && self.state.raw_node(*child).is_some()
                        {
                            return None;
                        }
                        if let Some(old) = old {
                            let links = &mut row(&mut rows, previous, old.parent)?.children;
                            let i = links.iter().position(|l| l.child == *child)?;
                            if !exact(&links[i], &old.link)
                                || old.previous != i.checked_sub(1).map(|i| links[i].child)
                                || old.next != links.get(i + 1).map(|l| l.child)
                            {
                                return None;
                            }
                            links.remove(i);
                        }
                        if let Some(new) = new {
                            if new.link.child != *child {
                                return None;
                            }
                            let links = &mut row(&mut rows, previous, new.parent)?.children;
                            let i = match new.previous {
                                Some(p) => links.iter().position(|l| l.child == p)? + 1,
                                None => 0,
                            };
                            if links.get(i).map(|l| l.child) != new.next
                                || links.iter().any(|l| l.child == *child)
                            {
                                return None;
                            }
                            links.insert(i, new.link);
                        }
                    }
                    [Segment::Key(root), Segment::Node(id), tail @ ..] if root == "nodes" => {
                        let name = match tail {
                            [Segment::Key(k)] if matches!(k.as_str(), "name" | "visible") => {
                                k.clone()
                            }
                            [Segment::Key(c), Segment::Key(k)] if c == "content" && k == "text" => {
                                k.clone()
                            }
                            [Segment::Key(c), Segment::Key(attrs), Segment::Key(k)]
                                if c == "content" && attrs == "attributes" =>
                            {
                                format!("attribute.{k}")
                            }
                            _ => return None,
                        };
                        let semantic = |v| match v {
                            None => Some(V::Null),
                            Some(Value::String(v)) => Some(V::Text(v)),
                            Some(Value::Bool(v)) => Some(V::Bool(v)),
                            _ => None,
                        };
                        let target = row(&mut rows, previous, *id)?;
                        if effect::read(target, &name).ok()? != semantic(b)? {
                            return None;
                        }
                        effect::write(target, &name, &semantic(a)?).ok()?;
                    }
                    _ => return None,
                }
            }
            let mut count = previous.nodes.len();
            for (id, v) in &rows {
                let was = previous.nodes.contains_key(id);
                if was != v.is_some() {
                    if !seen.contains(&vec![Segment::Key("nodes".into()), Segment::Child(*id)]) {
                        return None;
                    }
                    if was {
                        count = count.checked_sub(1)?
                    } else {
                        count = count.checked_add(1)?
                    }
                }
            }
            if count != self.node_count()
                || style.as_deref().unwrap_or(&previous.stylesheet) != self.stylesheet()
            {
                return None;
            }
            for (id, row) in &rows {
                let current = self
                    .state
                    .raw_node(*id)
                    .map(|n| self.state.tree.borrow_or_project(n));
                if !exact(&current.as_deref(), &row.as_ref()) {
                    return None;
                }
            }
            Some(UiLayoutReadPatch {
                rows,
                style,
                properties,
            })
        }
    }
}

#[cfg(test)]
#[path = "current_query_tests.rs"]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "current_query_discovery_tests.rs"]
mod discovery_tests;
