//! 蓝图工作态只读租约（`BlueprintWorkingDefinition`/`BlueprintWorkingGraph`）与增量目标投影。

use super::*;

/// An immutable lease on the current typed definition. Clone only shares roots.
/// Graph nodes are read through the lease, including every accepted scalar delta.
#[derive(Clone)]
pub struct BlueprintWorkingDefinition {
    pub(super) state: Arc<Working>,
}

/// Current graph projection without a byte image or an owned full graph clone.
#[derive(Clone)]
pub struct BlueprintWorkingGraph {
    pub(super) state: Arc<Working>,
    pub(super) graph: GraphId,
    pub(super) source_index: Option<usize>,
}

pub fn project_working_definition(
    bytes: &cell_project::ProjectDocumentBytes,
) -> Option<BlueprintWorkingDefinition> {
    working_definition_from_state(bytes.working_state()?.as_ref())
}

/// Borrows an embedded component through its owning immutable root.
pub fn working_definition_from_state(
    state: &dyn ProjectDomainWorkingState,
) -> Option<BlueprintWorkingDefinition> {
    state
        .as_any()
        .and_then(working_definition_from_component)
        .or_else(|| working_definition_from_component(state.component(state.schema())?))
}
/// A read-only definition lease borrowed from an owning Project root component.
pub fn working_definition_from_component(
    any: &dyn std::any::Any,
) -> Option<BlueprintWorkingDefinition> {
    if let Some(component) = any.downcast_ref::<BlueprintWorkingDefinition>() {
        return Some(component.clone());
    }
    if let Some(state) = any.downcast_ref::<Working>() {
        return Some(BlueprintWorkingDefinition {
            state: Arc::new(state.clone()),
        });
    }
    let embedded = any.downcast_ref::<embedded::EmbeddedWorking>()?;
    (embedded.definitions.len() == 1).then(|| BlueprintWorkingDefinition {
        state: embedded.definitions.values().next().unwrap().clone(),
    })
}

pub fn project_working_definition_for(
    bytes: &cell_project::ProjectDocumentBytes,
    definition: DefinitionId,
) -> Option<BlueprintWorkingDefinition> {
    if let Some(lease) = project_working_definition(bytes).filter(|lease| lease.id() == definition)
    {
        return Some(lease);
    }
    let state = bytes.working_state()?;
    let any = state.as_any()?;
    let embedded = any
        .downcast_ref::<embedded::EmbeddedWorking>()
        .or_else(|| {
            state
                .component(state.schema())?
                .downcast_ref::<embedded::EmbeddedWorking>()
        })?;
    Some(BlueprintWorkingDefinition {
        state: embedded.definitions.get(&definition)?.clone(),
    })
}

pub fn project_working_graph(
    bytes: &cell_project::ProjectDocumentBytes,
    target: GraphTarget,
) -> Option<BlueprintWorkingGraph> {
    let GraphTarget::Definition { definition, .. } = target;
    // 内嵌宿主保存自己的壳和分页；直接借用其当前的只读定义索引。
    // 不物化整个 Scene/Effect，也不把宿主壳误作独立蓝图。
    if let Some(index) = bytes.component(BlueprintWorkingDefinition::COMPONENT_SCHEMA)
        && let Some(definition) = index.downcast_ref::<BlueprintWorkingDefinition>()
    {
        return definition.graph(target);
    }
    project_working_definition_for(bytes, definition)?.graph(target)
}

impl BlueprintWorkingDefinition {
    /// 宿主通过 ProjectDomainWorkingState::component 暴露只读定义租约。
    pub const COMPONENT_SCHEMA: &'static str = DEFINITION_COMPONENT_SCHEMA;

    /// Branch/path work of the latest transition (summed for move batches),
    /// including declaration/name roots and reverse-validation group scratch.
    /// This does not count scans, payload bytes, allocator traffic or live memory.
    pub fn collection_edit_stats(&self) -> CollectionEditStats {
        self.state.collection_edit_stats
    }
    pub fn variables_iter(&self) -> impl Clone + ExactSizeIterator<Item = &VariableDeclaration> {
        self.state.variables.iter()
    }
    pub fn interfaces_iter(&self) -> impl Clone + ExactSizeIterator<Item = &InterfaceDeclaration> {
        self.state.interfaces.iter()
    }
    pub fn variable_count(&self) -> usize {
        self.state.variables.len()
    }
    pub fn interface_count(&self) -> usize {
        self.state.interfaces.len()
    }
    pub fn variable(&self, id: blueprint_definition::VariableId) -> Option<&VariableDeclaration> {
        self.state.variables.get(&id)
    }
    pub fn interface(&self, id: blueprint_definition::ExportId) -> Option<&InterfaceDeclaration> {
        self.state.interfaces.get(&id)
    }
    /// Borrow the immutable import snapshot for local field views/replay.
    pub fn library_imports(&self) -> &[blueprint_definition::LibraryImport] {
        &self.state.schema_source().library_imports
    }
    pub fn asset(&self) -> AssetId {
        self.state.base.asset
    }
    pub fn id(&self) -> DefinitionId {
        self.state.base.document.definition().id
    }
    pub fn main_graph(&self) -> Option<GraphId> {
        match &self.state.base.document {
            Document::Program(document) => Some(document.main_graph),
            Document::Definition(_) if self.state.headers.is_some() => {
                self.state.current_members.main_event_graph()
            }
            Document::Library(_) | Document::Definition(_) => None,
        }
    }
    pub(crate) fn main_event_graph(&self) -> Option<GraphId> {
        self.state.current_members.main_event_graph()
    }
    pub fn graph(&self, target: GraphTarget) -> Option<BlueprintWorkingGraph> {
        let GraphTarget::Definition { definition, graph } = target;
        if definition != self.id() {
            return None;
        }
        let source_index = match &self.state.headers {
            Some(headers) => headers.graphs.get(&graph)?.source,
            None => Some(
                self.state
                    .base
                    .document
                    .definition()
                    .graphs
                    .iter()
                    .position(|g| g.id == graph)?,
            ),
        };
        Some(BlueprintWorkingGraph {
            state: self.state.clone(),
            graph,
            source_index,
        })
    }
    pub fn graph_targets(&self) -> impl Iterator<Item = GraphTarget> + '_ {
        let headers = self.state.headers.as_ref();
        let baseline = headers
            .is_none()
            .then_some(self.state.base.document.definition().graphs.as_slice());
        headers
            .into_iter()
            .flat_map(|h| h.graphs.iter().map(|(id, _)| *id))
            .chain(baseline.into_iter().flatten().map(|g| g.id))
            .map(|graph| GraphTarget::Definition {
                definition: self.id(),
                graph,
            })
    }
    /// Exact accepted identity roots for domain record codecs, including retired
    /// identities. None means this host has no standalone identity-root contract.
    pub fn known_node_identities(
        &self,
    ) -> Option<impl Iterator<Item = (NodeId, GraphId, bool)> + '_> {
        Some(self.state.node_indexes.as_ref()?.known_nodes())
    }
    pub fn known_pin_identities(
        &self,
    ) -> Option<impl Iterator<Item = (BlueprintPinId, GraphId, NodeId, bool, usize)> + '_> {
        Some(self.state.node_indexes.as_ref()?.known_pins())
    }
    pub fn accepted_insert_proofs(
        &self,
    ) -> Option<impl Iterator<Item = (GraphId, NodeId, db::BlobId)> + '_> {
        Some(self.state.node_indexes.as_ref()?.accepted_insert_proofs())
    }
    pub fn bindings_iter(&self) -> impl Clone + ExactSizeIterator<Item = &BindingDeclaration> {
        let source = &self.state.base.document.definition().bindings;
        match &self.state.headers {
            Some(h) => definition_headers::Rows::Current {
                rows: h.bindings.iter(),
                source,
            },
            None => definition_headers::Rows::Baseline(source.iter()),
        }
    }
    pub fn bindings(&self) -> std::borrow::Cow<'_, [BindingDeclaration]> {
        match &self.state.headers {
            Some(_) => std::borrow::Cow::Owned(self.bindings_iter().cloned().collect()),
            None => std::borrow::Cow::Borrowed(&self.state.base.document.definition().bindings),
        }
    }
    pub fn events(&self) -> impl Clone + ExactSizeIterator<Item = &EventDeclaration> {
        self.state.current_members.events()
    }
    pub fn handlers(
        &self,
    ) -> impl Clone + ExactSizeIterator<Item = &blueprint_definition::EventHandlerDeclaration> {
        self.state.current_members.handlers()
    }
    pub fn known_handler_records(
        &self,
    ) -> impl Iterator<
        Item = (
            blueprint_definition::HandlerId,
            bool,
            &blueprint_definition::EventHandlerDeclaration,
            Option<blueprint_definition::HandlerId>,
            Option<blueprint_definition::HandlerId>,
        ),
    > {
        self.state.current_members.known_handlers()
    }
    pub(crate) fn prepare_paged_action(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
    ) -> Result<
        Option<(
            ProjectDomainDeltaResult,
            Option<Arc<dyn ProjectDomainWorkingState>>,
        )>,
        ProjectCommandError,
    > {
        let mut candidate = None;
        let result = if request.operation.as_str() == "blueprint.node_create" {
            self.state.prepare_node_insert_capture(
                self.asset(),
                revision,
                request,
                context,
                Some(&mut candidate),
                crate::document_pages::node_create_schema(),
            )?
        } else {
            self.state.prepare_with_context_capture(
                self.asset(),
                revision,
                request,
                Some(context),
                Some(&mut candidate),
            )?
        };
        Ok(result.map(|mut result| {
            let next = candidate.as_ref().unwrap_or(&self.state);
            self.state.scope_paged_clone_diff(next, &mut result.diff);
            next.scope_paged_clone_diff(&self.state, &mut result.reverse_diff);
            let candidate =
                candidate.map(|root| Arc::new(root) as Arc<dyn ProjectDomainWorkingState>);
            (result, candidate)
        }))
    }

    /// Explicit full typed snapshot for compilation/export. This clones the
    /// complete definition; warm projection delivery should use graph leases.
    pub fn materialize(&self) -> BlueprintDefinition {
        self.state.materialize_definition()
    }
}

impl Working {
    /// The shared row producer also serves embedded hosts. Only paged Program
    /// receipts use the same-graph duplicate policy exposed by their query.
    pub(super) fn scope_paged_clone(&self, row: &mut cell_semantics::SemanticNode) {
        row.affordances.retain(|action| {
            action.operation.as_str() != "blueprint.node_clone"
                || self
                    .image(&row.reference)
                    .is_ok_and(|(_, image)| crate::fragment::can_duplicate_record(&image.node))
        });
    }

    fn scope_paged_clone_diff(&self, next: &Self, diff: &mut SemanticDiff) {
        for change in &mut diff.changes {
            match change {
                SemanticChange::NodeAdded { node } => next.scope_paged_clone(node),
                SemanticChange::NodeUpdated { before, after } => {
                    self.scope_paged_clone(before);
                    next.scope_paged_clone(after);
                }
                _ => {}
            }
        }
    }
}

impl BlueprintWorkingGraph {
    pub(super) fn baseline(&self) -> Option<&GraphDefinition> {
        self.source_index
            .map(|i| &self.state.base.document.definition().graphs[i])
    }
    pub(super) fn data(&self) -> &GraphData {
        &self.baseline().expect("legacy graph data source").data
    }
    pub fn target(&self) -> GraphTarget {
        GraphTarget::Definition {
            definition: self.state.base.document.definition().id,
            graph: self.graph,
        }
    }
    pub fn asset(&self) -> AssetId {
        self.state.base.asset
    }
    pub fn name(&self) -> &str {
        self.state
            .headers
            .as_ref()
            .and_then(|h| h.graphs.get(&self.graph))
            .and_then(|g| g.name.as_deref())
            .or_else(|| self.baseline().map(|g| g.name.as_str()))
            .expect("current graph name")
    }
    pub(super) fn node_members(&self) -> &NodeMembers {
        self.state
            .node_tables
            .get(&self.graph)
            .expect("validated current graph members")
    }
    pub fn nodes(&self) -> impl Iterator<Item = &NodeData> {
        self.node_members()
            .iter()
            .map(|(_, image)| image.node.as_ref())
    }
    pub(crate) fn appended_nodes(&self, before: &Self) -> Result<Vec<NodeId>, ProjectCommandError> {
        let rows = self.node_members();
        let mut tail = rows.tail();
        let mut added = Vec::new();
        for _ in before.node_count()..self.node_count() {
            let id = tail.ok_or_else(|| invalid("appended Program node order missing"))?;
            if before.node(id).is_some() {
                return Err(invalid("Program growth must append fresh nodes"));
            }
            added.push(id);
            tail = rows.previous(&id).copied().flatten();
        }
        if tail != before.node_members().tail() {
            return Err(invalid("Program append anchor differs"));
        }
        added.reverse();
        Ok(added)
    }
    pub(crate) fn tail_node(&self) -> Option<NodeId> {
        self.node_members().tail()
    }
    pub fn node_count(&self) -> usize {
        self.node_members().len()
    }
    /// Borrowed current slot inventory; retired payloads and stable slot links
    /// remain observable separately from the live canonical Node list.
    pub fn known_node_records(
        &self,
    ) -> impl Iterator<
        Item = (
            NodeId,
            bool,
            &NodeData,
            Option<&NodePresentation>,
            Option<NodeId>,
            Option<NodeId>,
        ),
    > {
        let members = self.node_members();
        members.known_iter().map(move |(id, live, image)| {
            (
                id,
                live,
                image.node.as_ref(),
                image.presentation.as_ref(),
                *members.previous(&id).unwrap(),
                *members.next(&id).unwrap(),
            )
        })
    }
    pub fn node(&self, id: NodeId) -> Option<&NodeData> {
        self.node_members()
            .get(&id)
            .map(|image| image.node.as_ref())
    }
    pub fn node_presentation(&self, id: NodeId) -> Option<std::borrow::Cow<'_, NodePresentation>> {
        let image = self.node_members().get(&id)?;
        Some(image.presentation.as_ref().map_or_else(
            || std::borrow::Cow::Owned(NodePresentation::for_node(image.node.as_ref(), [0., 0.])),
            std::borrow::Cow::Borrowed,
        ))
    }
    /// Exact current override; absence is preserved independently of default geometry.
    pub fn node_presentation_override(&self, id: NodeId) -> Option<&NodePresentation> {
        self.node_members().get(&id)?.presentation.as_ref()
    }
    pub fn node_view(&self, id: NodeId) -> Option<BlueprintNode> {
        let node = self.node(id)?;
        let appearance = self.node_presentation(id)?;
        Some(BlueprintNode {
            id,
            template: node.template,
            title: node.title.clone(),
            enabled: node.enabled,
            property: node.property.clone(),
            format_text_arguments: node.format_text_arguments,
            pin_ids: node.pins.clone(),
            dynamic_pins: node.dynamic_pins.clone(),
            position: math::Vec2::new(appearance.position[0], appearance.position[1]),
            size: math::Vec2::new(appearance.size[0], appearance.size[1]),
        })
    }
    pub fn connections_iter(
        &self,
    ) -> impl Clone + ExactSizeIterator<Item = &ConnectionData> + std::iter::FusedIterator {
        let graph = self.graph;
        match &self.state.wires {
            Some(wires) => wire_state::ConnectionsIter::Program(wires.graph(graph).connections()),
            None => wire_state::ConnectionsIter::Other(self.data().connections.iter()),
        }
    }
    pub fn connection_count(&self) -> usize {
        let graph = self.graph;
        self.state.wires.as_ref().map_or_else(
            || self.data().connections.len(),
            |wires| wires.graph(graph).edges.len(),
        )
    }
    pub fn groups_iter(
        &self,
    ) -> impl Clone + ExactSizeIterator<Item = (blueprint_definition::PresentationId, &CollapsedGroup)>
    {
        self.state
            .groups
            .get(&self.graph)
            .expect("current graph groups")
            .iter()
            .map(|(id, group)| (*id, group))
    }
    pub fn group(&self, id: blueprint_definition::PresentationId) -> Option<&CollapsedGroup> {
        self.state
            .groups
            .get(&self.graph)
            .expect("current graph groups")
            .get(&id)
    }
    pub fn comments(&self) -> impl Clone + ExactSizeIterator<Item = (PresentationId, &CommentBox)> {
        let graph = self.graph;
        self.state
            .current_members
            .comments(graph)
            .iter()
            .map(|(id, value)| (*id, value))
    }
    pub fn group_pins(
        &self,
    ) -> impl Clone + ExactSizeIterator<Item = (PresentationId, &Vec<blueprint_definition::GroupPin>)>
    {
        let graph = self.graph;
        self.state
            .current_members
            .group_pins(graph)
            .iter()
            .map(|(id, value)| (*id, value))
    }
    pub fn routes_iter(
        &self,
    ) -> impl Clone + ExactSizeIterator<Item = (PresentationId, &WireRoute)> + std::iter::FusedIterator
    {
        let graph = self.graph;
        match &self.state.wires {
            Some(wires) => wire_state::RoutesIter::Program(wires.graph(graph).routes.iter()),
            None => wire_state::RoutesIter::Other(self.data().presentation.routes.iter()),
        }
    }
    pub fn route(&self, id: PresentationId) -> Option<&WireRoute> {
        let graph = self.graph;
        match &self.state.wires {
            Some(wires) => wires.graph(graph).routes.get(&id),
            None => self.data().presentation.routes.get(&id),
        }
    }

    pub fn locals_iter(&self) -> impl Clone + ExactSizeIterator<Item = &LocalVariableDeclaration> {
        let source = self.baseline().map_or(&[][..], |g| g.locals.as_slice());
        match self
            .state
            .headers
            .as_ref()
            .and_then(|h| h.graphs.get(&self.graph))
        {
            Some(g) => definition_headers::Rows::Current {
                rows: g.locals.iter(),
                source,
            },
            None => definition_headers::Rows::Baseline(source.iter()),
        }
    }
    pub fn local_count(&self) -> usize {
        self.locals_iter().len()
    }
    pub fn locals(&self) -> std::borrow::Cow<'_, [LocalVariableDeclaration]> {
        match &self.state.headers {
            Some(_) => std::borrow::Cow::Owned(self.locals_iter().cloned().collect()),
            None => {
                std::borrow::Cow::Borrowed(&self.baseline().expect("legacy graph header").locals)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum BlueprintIncrementalTarget {
    Node {
        graph: GraphTarget,
        node: NodeId,
    },
    Variable {
        definition: DefinitionId,
        variable: VariableId,
    },
    Interface {
        definition: DefinitionId,
        interface: ExportId,
    },
}

/// Discover the actual persistent node/member footprint in an Accepted receipt.
/// None means a structural/byte-adapter receipt requiring an explicit read.
/// GUI delivery must still match the receipt cursor and owning project/asset.
pub fn project_incremental_targets(
    changes: &[cell_project::ProjectChange],
    asset: AssetId,
) -> Option<Vec<BlueprintIncrementalTarget>> {
    let mut targets = std::collections::BTreeSet::new();
    let mut semantic = false;
    for change in changes {
        match change {
            cell_project::ProjectChange::WorkingCopyChanged { asset: owner, .. }
                if *owner == asset => {}
            cell_project::ProjectChange::Semantic {
                asset: owner, diff, ..
            } if *owner == asset => {
                semantic = true;
                for change in &diff.changes {
                    if let SemanticChange::PropertyChanged {
                        target, property, ..
                    } = change
                    {
                        if matches!(
                            property.as_str(),
                            "behavior.node_title"
                                | "behavior.node_enabled"
                                | "behavior.node_property"
                                | "behavior.node_presentation"
                        ) {
                            let (owner, graph, node) = parse_node_target(target)?;
                            if owner != asset.into_raw() {
                                return None;
                            }
                            targets.insert(BlueprintIncrementalTarget::Node { graph, node });
                        } else if matches!(
                            property.as_str(),
                            "behavior.variable_name"
                                | "behavior.variable_default"
                                | "behavior.interface_name"
                        ) {
                            let cell_semantics::SemanticIdentity::DocumentPath { document, path } =
                                &target.identity
                            else {
                                return None;
                            };
                            if *document != asset.into_raw() {
                                return None;
                            }
                            let parts = path.as_str().split('/').collect::<Vec<_>>();
                            let ["behavior", definition, collection, id] = parts.as_slice() else {
                                return None;
                            };
                            let definition = definition.parse::<DefinitionId>().ok()?;
                            let member = match (property.as_str(), *collection) {
                                (
                                    "behavior.variable_name" | "behavior.variable_default",
                                    "variables",
                                ) => {
                                    let variable = id.parse::<VariableId>().ok()?;
                                    if behavior::member_ref(
                                        *document,
                                        definition,
                                        "variables",
                                        variable,
                                    ) != *target
                                    {
                                        return None;
                                    }
                                    BlueprintIncrementalTarget::Variable {
                                        definition,
                                        variable,
                                    }
                                }
                                ("behavior.interface_name", "interfaces") => {
                                    let interface = id.parse::<ExportId>().ok()?;
                                    if behavior::member_ref(
                                        *document,
                                        definition,
                                        "interfaces",
                                        interface,
                                    ) != *target
                                    {
                                        return None;
                                    }
                                    BlueprintIncrementalTarget::Interface {
                                        definition,
                                        interface,
                                    }
                                }
                                _ => return None,
                            };
                            targets.insert(member);
                        } else if !property.as_str().starts_with("blueprint.")
                            || parse_node_target(target)
                                .map(|(owner, _, _)| owner)
                                .or_else(|| parse_pin_target(target).map(|(owner, _, _, _)| owner))
                                != Some(asset.into_raw())
                        {
                            return None;
                        }
                    } else if let SemanticChange::NodeEnabledChanged {
                        target,
                        before,
                        after,
                    } = change
                    {
                        // A state patch is projection evidence only. The exact
                        // canonical author witness is still required to name
                        // an editable footprint, and the mirror validates it
                        // against its current baseline before changing a row.
                        if before == after
                            || parse_node_target(target)
                                .map(|(owner, _, _)| owner)
                                .or_else(|| parse_pin_target(target).map(|(owner, _, _, _)| owner))
                                != Some(asset.into_raw())
                        {
                            return None;
                        }
                    } else if let SemanticChange::NodeUpdated { before, after } = change {
                        if before.reference != after.reference
                            || parse_node_target(&before.reference)
                                .map(|(owner, _, _)| owner)
                                .or_else(|| {
                                    parse_pin_target(&before.reference)
                                        .map(|(owner, _, _, _)| owner)
                                })
                                != Some(asset.into_raw())
                        {
                            return None;
                        }
                    } else {
                        return None;
                    }
                }
            }
            _ => return None,
        }
    }
    (semantic && !targets.is_empty()).then(|| targets.into_iter().collect())
}

impl BlueprintWorkingGraph {
    /// Use the two accepted roots, including neighbours whose order links were
    /// repaired by the wire kernel. A semantic query can omit those records.
    pub(crate) fn changed_topology_keys(
        &self,
        next: &Self,
    ) -> Result<Vec<BlueprintDefinitionRecordKey>, ProjectCommandError> {
        use BlueprintDefinitionRecordKey as K;
        let g = self.graph;
        let mut keys = Vec::new();
        let before = self
            .state
            .wires
            .as_ref()
            .ok_or_else(|| invalid("missing wire index"))?
            .graph(g);
        let after = next
            .state
            .wires
            .as_ref()
            .ok_or_else(|| invalid("missing wire index"))?
            .graph(g);
        before.edges.visit_changed_keys(&after.edges, |e| {
            keys.push(K::Wire(g, e.from_node, e.from_pin, e.to_node, e.to_pin));
        });
        before
            .routes
            .visit_changed_keys(&after.routes, |id| keys.push(K::Route(g, *id)));
        self.state
            .graph_groups(g)
            .visit_changed_keys(next.state.graph_groups(g), |id| keys.push(K::Group(g, *id)));
        let a = &self.state.current_members;
        let b = &next.state.current_members;
        a.comments(g)
            .visit_changed_keys(b.comments(g), |id| keys.push(K::Comment(g, *id)));
        a.group_pins(g)
            .visit_changed_keys(b.group_pins(g), |id| keys.push(K::GroupPins(g, *id)));
        Ok(keys)
    }

    pub(crate) fn wire_predecessor(&self, edge: &ConnectionData) -> Option<Option<ConnectionData>> {
        let link = self
            .state
            .wires
            .as_ref()?
            .graph(self.graph)
            .edges
            .get(&wire_state::EdgeKey::from(edge))?;
        Some(link.previous.map(|p| ConnectionData {
            from_node: p.from_node,
            from_pin: p.from_pin,
            to_node: p.to_node,
            to_pin: p.to_pin,
        }))
    }

    pub(crate) fn comment_row(&self, id: PresentationId) -> Option<&CommentBox> {
        self.state.current_members.comments(self.graph).get(&id)
    }

    pub(crate) fn group_pin_row(&self, id: PresentationId) -> Option<&Vec<GroupPin>> {
        self.state.current_members.group_pins(self.graph).get(&id)
    }
}
