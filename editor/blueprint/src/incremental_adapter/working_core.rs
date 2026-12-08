//! `Working` 增量状态的核心索引维护、节点与字段变更应用逻辑。

use super::*;

impl Working {
    // Only builders that paid for every current root, metric and cache install
    // these indexes. Legacy embedded/Library shells have no structural capability.
    pub(super) fn indexed_definition(&self) -> bool {
        self.node_indexes.is_some()
            && matches!(
                (&self.base.document, self.schema),
                (Document::Program(_), PROGRAM_SCHEMA)
                    | (Document::Definition(_), DEFINITION_COMPONENT_SCHEMA)
            )
    }
    pub(super) fn current_binding_kind(&self, id: BindingId) -> Option<BindingKind> {
        let base = self.base.document.definition();
        match &self.headers {
            Some(h) => h.bindings.get(&id).map(|r| r.read(&base.bindings).kind),
            None => base.bindings.iter().find(|b| b.id == id).map(|b| b.kind),
        }
    }
    pub(super) fn validate_library_context(&self, property: &NodeProperty) -> Result<(), ProjectCommandError> {
        self.base
            .document
            .validate_library_context(self.schema_source(), property, |id| {
                self.current_binding_kind(id)
            })
    }
    pub(super) fn requires_enabled(
        &self,
        reference: &SemanticRef,
        graph: GraphId,
        template: NodeTemplate,
    ) -> bool {
        if let Some(indexes) = &self.node_indexes {
            indexes.is_function_graph(graph)
                && matches!(template, NodeTemplate::FunctionEntry | NodeTemplate::Return)
        } else {
            self.base.required_enabled.contains(reference)
        }
    }
    pub(super) fn check_node_raw_domain(&self, node: &NodeData) -> Result<(), ProjectCommandError> {
        let Some(headers) = &self.headers else {
            return Ok(());
        };
        let indexes = self.indexes();
        if headers.identities.contains(node.id.as_raw())
            || indexes.has_known_pin(BlueprintPinId::from_raw(*node.id.as_raw()))
            || node.pins.iter().any(|pin| {
                pin.as_raw() == node.id.as_raw()
                    || headers.identities.contains(pin.as_raw())
                    || indexes.has_known_node(NodeId::from_raw(*pin.as_raw()))
            })
        {
            return Err(invalid(
                "node or Pin reuses a Definition identity from another domain",
            ));
        }
        Ok(())
    }
    pub(super) fn indexes(&self) -> &node_insert::NodeIndexes {
        self.node_indexes
            .as_ref()
            .expect("standalone indexed author root")
    }
    pub(super) fn refresh_retained_native(&mut self) -> Result<(), ProjectCommandError> {
        let Some(indexes) = &self.node_indexes else {
            self.retained_native = 0;
            return Ok(());
        };
        self.retained_native = node_budget::sum(&[
            self.base.retained_native,
            self.signature_native,
            indexes.retained_native()?,
            match (&self.wires, &self.base.initial_wires) {
                (Some(current), Some(base)) => node_budget::sum(&[
                    base.retained_native(),
                    if current.shares_root(base) {
                        0
                    } else {
                        current.retained_native()
                    },
                ])?,
                (Some(current), None) => current.retained_native(),
                (None, Some(base)) => base.retained_native(),
                (None, None) => 0,
            },
            node_budget::members(
                indexes.live_count(),
                indexes.known_count().saturating_sub(indexes.live_count()),
            )?,
            node_budget::map::<GraphId, NodeMembers>(self.node_tables.len())?,
            node_budget::map::<NodeKey, ()>(self.changed_nodes.len())?,
            self.aux_native,
            self.current_members.retained_native(),
            self.headers.as_ref().map_or(0, |h| h.retained),
            self.witness_shapes
                .as_ref()
                .map(|s| s.root_retained())
                .transpose()?
                .unwrap_or(0),
            node_budget::map::<GraphId, PersistentAuthorMap<PresentationId, CollapsedGroup>>(
                self.groups.len(),
            )?,
            std::mem::size_of::<Self>() as u64 + 256,
        ])?;
        Ok(())
    }
    /// Shared exact original-byte fast-path predicate for standalone and embedded
    /// hosts. Called only at explicit encoding boundaries, never to read a slice.
    pub(super) fn current_mode_candidate(
        &self,
        graph: GraphId,
        current: &NodeData,
        presentation: Option<&NodePresentation>,
        mode: LibraryErrorMode,
        assigned_pins: Option<&[BlueprintPinId]>,
    ) -> Result<(NodeData, Option<NodePresentation>), ProjectCommandError> {
        if let Some(wires) = &self.wires {
            crate::library_error_authoring::mode_candidate_with_connections(
                self.schema_source(),
                graph,
                current,
                presentation,
                mode,
                assigned_pins,
                &|node, pin| wires.graph(graph).has_pin(node, pin),
            )
        } else {
            crate::library_error_authoring::mode_candidate(
                self.schema_source(),
                graph,
                current,
                presentation,
                mode,
                assigned_pins,
            )
        }
    }
    pub(super) fn is_original(&self) -> bool {
        let definition = self.base.document.definition();
        self.headers
            .as_ref()
            .is_none_or(|h| h.exact_original(definition))
            && self.changed_nodes.is_empty()
            && self.current_members.exact_original(definition)
            && match (&self.wires, &self.base.initial_wires) {
                (Some(current), Some(base)) => current.exact_contents(base),
                (None, None) => true,
                _ => false,
            }
            && self.groups.len() == definition.graphs.len()
            && definition.graphs.iter().all(|graph| {
                self.groups.get(&graph.id).is_some_and(|groups| {
                    groups.len() == graph.data.presentation.groups.len()
                        && groups.iter().eq(graph.data.presentation.groups.iter())
                })
            })
            && self.variables.len() == definition.variables.len()
            && self
                .variables
                .iter()
                .zip(&definition.variables)
                .all(|(a, b)| exact_json_eq(a, b))
            && self.interfaces.iter().eq(definition.interfaces.iter())
    }
    pub(super) fn variable_from_ref(
        &self,
        target: &SemanticRef,
    ) -> Result<(VariableId, &VariableDeclaration), ProjectCommandError> {
        let DeclarationTarget::Variable(definition, id) =
            declaration_target(self.base.asset, target)?
        else {
            return Err(invalid("variable Ref kind differs"));
        };
        if definition != self.base.document.definition().id {
            return Err(invalid("variable definition differs"));
        }
        self.variables
            .get(&id)
            .map(|value| (id, value))
            .ok_or_else(|| invalid("current variable identity missing"))
    }
    pub(super) fn interface_from_ref(
        &self,
        target: &SemanticRef,
    ) -> Result<(blueprint_definition::ExportId, &InterfaceDeclaration), ProjectCommandError> {
        let DeclarationTarget::Interface(definition, id) =
            declaration_target(self.base.asset, target)?
        else {
            return Err(invalid("interface Ref kind differs"));
        };
        if definition != self.base.document.definition().id {
            return Err(invalid("interface definition differs"));
        }
        self.interfaces
            .get(&id)
            .map(|value| (id, value))
            .ok_or_else(|| invalid("current interface identity missing"))
    }
    #[cfg(test)]
    pub(super) fn group_table(
        &self,
        graph_index: usize,
    ) -> &PersistentAuthorMap<PresentationId, CollapsedGroup> {
        let id = self.base.document.definition().graphs[graph_index].id;
        self.graph_groups(id)
    }
    pub(super) fn graph_groups(&self, id: GraphId) -> &PersistentAuthorMap<PresentationId, CollapsedGroup> {
        self.groups.get(&id).expect("current graph group table")
    }
    pub(super) fn replace_group(
        &mut self,
        graph: GraphId,
        id: PresentationId,
        group: CollapsedGroup,
    ) -> Result<CollectionEditStats, ProjectCommandError> {
        let before = self.graph_groups(graph).get(&id).cloned();
        let (current, c) = self.current_members.replace_group_metadata(
            graph,
            id,
            before.as_ref(),
            Some(&group),
        )?;
        let (members, a) = self.graph_groups(graph).inserted(id, group);
        let (groups, b) = self.groups.inserted(graph, members);
        self.groups = groups;
        self.current_members = current;
        a.checked_add(b)
            .and_then(|w| w.checked_add(c))
            .map_err(|_| invalid("group collection work count overflow"))
    }
    pub(super) fn materialize_definition(&self) -> BlueprintDefinition {
        let base = self.base.document.definition();
        let mut definition = if self.headers.is_some() {
            // Current component roots supply graph, local, node, edge and
            // declaration bodies. Only unchanged library/type sources are copied.
            BlueprintDefinition {
                id: base.id,
                types: base.types.clone(),
                imports: base.imports.clone(),
                library_imports: base.library_imports.clone(),
                main_event_graph: self.current_members.main_event_graph(),
                graphs: Vec::new(),
                variables: Vec::new(),
                events: Vec::new(),
                interfaces: Vec::new(),
                handlers: Vec::new(),
                bindings: Vec::new(),
            }
        } else {
            base.clone()
        };
        self.write_current_members(&mut definition);
        self.apply_node_images(&mut definition);
        definition
    }
    pub(super) fn write_current_members(&self, definition: &mut BlueprintDefinition) {
        // Explicit full DTO construction for canonical encode/materialize only.
        if let Some(headers) = &self.headers {
            headers.install(self.base.document.definition(), definition);
        }
        self.current_members.install(definition);
        definition.variables = self.variables.iter().cloned().collect();
        definition.interfaces = self.interfaces.iter().cloned().collect();
        for graph in &mut definition.graphs {
            graph.data.presentation.groups = self
                .groups
                .get(&graph.id)
                .expect("validated graph group table")
                .iter()
                .map(|(id, group)| (*id, group.clone()))
                .collect();
        }
    }
    pub(super) fn base_image(&self, key: NodeKey) -> Option<&NodeImage> {
        self.base
            .initial_nodes
            .get(&key.0)
            .and_then(|nodes| nodes.get(&key.1))
    }
    pub(super) fn image(&self, target: &SemanticRef) -> Result<(NodeKey, NodeImage), ProjectCommandError> {
        let (owner, GraphTarget::Definition { definition, graph }, node) =
            parse_node_target(target)
                .ok_or_else(|| invalid("complete owning node identity missing"))?;
        if owner != self.base.asset.into_raw() || definition != self.base.document.definition().id {
            return Err(invalid("complete owning node identity differs"));
        }
        let image = self
            .node_tables
            .get(&graph)
            .and_then(|nodes| nodes.get(&node))
            .ok_or_else(|| invalid("complete owning node identity missing"))?;
        Ok(((graph, node), image.clone()))
    }
    /// Explicit complete graph DTO boundary, shared by canonical encode,
    /// compile/export materialization, organization and topology replay.
    pub(super) fn install_current_graph(&self, graph: GraphId, data: &mut GraphData) {
        let members = self
            .node_tables
            .get(&graph)
            .expect("validated graph member root");
        self.current_members.install_graph(graph, data);
        data.nodes = members
            .iter()
            .map(|(_, image)| image.node.as_ref().clone())
            .collect();
        data.presentation.nodes = members
            .iter()
            .filter_map(|(id, image)| image.presentation.as_ref().map(|p| (*id, p.clone())))
            .collect();
        if let Some(wires) = &self.wires {
            wires.graph(graph).install(data);
        }
    }
    pub(super) fn apply_node_images(&self, definition: &mut BlueprintDefinition) {
        if self.node_indexes.is_some() {
            for graph in &mut definition.graphs {
                self.install_current_graph(graph.id, &mut graph.data);
            }
        } else {
            for (key, _) in self.changed_nodes.iter() {
                let (graph, index) = self.base.locations[key];
                let image = self
                    .node_tables
                    .get(&key.0)
                    .and_then(|nodes| nodes.get(&key.1))
                    .expect("current node identity");
                let data = &mut definition.graphs[graph].data;
                data.nodes[index] = image.node.as_ref().clone();
                if let Some(presentation) = &image.presentation {
                    data.presentation.nodes.insert(key.1, presentation.clone());
                } else {
                    data.presentation.nodes.remove(&key.1);
                }
            }
        }
    }
    pub(super) fn editor(&self, image: &NodeImage) -> BlueprintEditor {
        crate::author_signature::target_editor(&image.node, image.presentation.as_ref())
    }
    pub(super) fn apply(&self, delta: &NodeDelta, reverse: bool) -> Result<Self, ProjectCommandError> {
        self.apply_field(delta, reverse, false)
    }
    pub(super) fn apply_field(
        &self,
        delta: &NodeDelta,
        reverse: bool,
        move_batch: bool,
    ) -> Result<Self, ProjectCommandError> {
        if delta.schema_version != 1
            || delta.asset != self.base.asset
            || json_len(delta) > MAX_DELTA_BYTES
        {
            return Err(invalid("incremental delta identity or budget differs"));
        }
        let (key, mut image) = self.image(&delta.target)?;
        let old = image.clone();
        macro_rules! assign {
            ($actual:expr, $before:expr, $after:expr) => {{
                let (expected, replacement) = if reverse {
                    ($after, $before)
                } else {
                    ($before, $after)
                };
                if !exact_json_eq(&$actual, expected) {
                    return Err(invalid("incremental delta old value differs"));
                }
                $actual = replacement.clone();
            }};
        }
        match &delta.edit {
            FieldDelta::LibraryErrorMode {
                before,
                after,
                before_presentation,
                after_presentation,
            } => {
                if self.indexed_definition() {
                    return Err(invalid("Program mode changes require PinShape1"));
                }
                let (_, target, _) = parse_node_target(&delta.target)
                    .ok_or_else(|| invalid("complete mode target required"))?;
                let GraphTarget::Definition { graph, .. } = target;
                let NodeProperty::LibraryCall(call) = &after.property else {
                    return Err(invalid("library mode delta requires a call node"));
                };
                let (expected, appearance) = self.current_mode_candidate(
                    graph,
                    before,
                    before_presentation.as_ref(),
                    call.error_mode,
                    Some(&after.pins),
                )?;
                if &expected != after.as_ref() || &appearance != after_presentation {
                    return Err(invalid(
                        "library mode delta differs from the actual signature transition",
                    ));
                }
                let (expected, replacement, expected_presentation, replacement_presentation) =
                    if reverse {
                        (after, before, after_presentation, before_presentation)
                    } else {
                        (before, after, before_presentation, after_presentation)
                    };
                if image.node.as_ref() != expected.as_ref()
                    || &image.presentation != expected_presentation
                {
                    return Err(invalid("library mode delta old image differs"));
                }
                if self.node_indexes.is_none() {
                    let mut pins = BTreeSet::new();
                    for (graph, members) in self.node_tables.iter() {
                        for (id, current) in members.iter() {
                            let node = if (*graph, *id) == key {
                                replacement.as_ref()
                            } else {
                                current.node.as_ref()
                            };
                            if node.pins.iter().any(|pin| !pins.insert(*pin)) {
                                return Err(invalid(
                                    "library mode delta duplicates a persistent Pin identity",
                                ));
                            }
                        }
                    }
                    if pins.len() > DefinitionLimits::default().ports {
                        return Err(invalid("library mode exceeds definition port budget"));
                    }
                }
                image.node = Arc::new(replacement.as_ref().clone());
                image.presentation = replacement_presentation.clone();
            }
            FieldDelta::Title { before, after } => {
                assign!(Arc::make_mut(&mut image.node).title, before, after)
            }
            FieldDelta::Enabled { before, after } => {
                assign!(Arc::make_mut(&mut image.node).enabled, before, after)
            }
            FieldDelta::Property { before, after } => {
                if matches!(before, NodeProperty::PrintString(_)) && !self.indexed_definition() {
                    return Err(invalid(
                        "PrintString field delta is only available for standalone programs",
                    ));
                }
                if matches!(before, NodeProperty::LibraryCall(_)) {
                    let (old, new) = if reverse {
                        (after, before)
                    } else {
                        (before, after)
                    };
                    crate::function_library::validate_override_delta(
                        self.schema_source(),
                        old,
                        new,
                        |id| self.current_binding_kind(id),
                    )?;
                    self.validate_library_context(new)?;
                } else if !fixed_property(before)
                    || !fixed_property(after)
                    || std::mem::discriminant(before) != std::mem::discriminant(after)
                {
                    return Err(invalid(
                        "incremental scalar cannot change a signature or declaration",
                    ));
                }
                assign!(Arc::make_mut(&mut image.node).property, before, after);
                if let NodeProperty::Color(values) = &image.node.property
                    && values.iter().any(|value| !(0. ..=1.).contains(value))
                {
                    return Err(invalid("color outside allowed range"));
                }
            }
            FieldDelta::Presentation { before, after } => {
                let original = before
                    .clone()
                    .unwrap_or_else(|| NodePresentation::for_node(&image.node, [0., 0.]));
                let replacement = after
                    .as_ref()
                    .ok_or_else(|| invalid("node presentation is required"))?;
                validate_presentation_edit(Some(&original), replacement, move_batch)?;
                assign!(image.presentation, before, after);
            }
        }
        // The exact current typed record was validated when this immutable
        // root was installed. These closed shared fields cannot alter property,
        // signature or identity; reuse that source validation instead of
        // traversing unrelated override trees and reconstructing Pin sets.
        let preserves_author_record = self.node_indexes.is_some()
            && matches!(
                delta.edit,
                FieldDelta::Title { .. }
                    | FieldDelta::Enabled { .. }
                    | FieldDelta::Presentation { .. }
            );
        if !preserves_author_record {
            image
                .node
                .validate()
                .map_err(|error| invalid(error.to_string()))?;
        }
        if self.requires_enabled(&delta.target, key.0, image.node.template) && !image.node.enabled {
            return Err(invalid(
                "function graph entry and return must remain enabled",
            ));
        }
        let text_bytes = if preserves_author_record {
            self.text_bytes
                .checked_sub(old.node.title.len())
                .and_then(|bytes| bytes.checked_add(image.node.title.len()))
        } else {
            self.text_bytes
                .checked_sub(node_text(&old.node))
                .and_then(|bytes| bytes.checked_add(node_text(&image.node)))
        }
        .filter(|bytes| *bytes <= DefinitionLimits::default().text_bytes)
        .ok_or_else(|| invalid("incremental text budget exceeded"))?;
        let node_changed = !Arc::ptr_eq(&old.node, &image.node);
        let public_metrics = self
            .node_indexes
            .as_ref()
            .and_then(|indexes| indexes.record_metrics(key))
            .map(|metric| {
                node_projection_metrics::public_replacement(
                    metric,
                    &old.node,
                    &image.node,
                    &delta.edit,
                )
            })
            .transpose()?
            .flatten();
        let node_len = |node: &NodeData| {
            // Only shared Title/Enabled retain JSON shape and use their cached
            // compact substitution below. Other touched records can add/remove
            // nested fields; count the real pretty stream and outer indentation.
            let indent = match &self.base.document {
                Document::Program(_) => 16,
                Document::Library(_) => 12,
                Document::Definition(_) if self.indexed_definition() => {
                    10 + ATTACHMENT_DEFINITION_INDENT
                }
                Document::Definition(_) => 10,
            };
            pretty_record_contribution(node, indent)
        };
        let old_len = if node_changed {
            if public_metrics.is_some() {
                self.indexes()
                    .node_compact_bytes(key)
                    .expect("public source record metric")
            } else {
                node_len(&old.node)
            }
        } else {
            0
        } + old.presentation.as_ref().map_or(0, json_len);
        let new_len = if node_changed {
            public_metrics.map_or_else(|| node_len(&image.node), |m| m.compact_bytes.get() as usize)
        } else {
            0
        } + image.presentation.as_ref().map_or(0, json_len);
        // An absent presentation entry needs its key and pretty-print whitespace.
        // Charge a conservative fixed allowance, refundable when Undo removes it.
        let extra = usize::from(old.presentation.is_none() && image.presentation.is_some()) * 1024;
        let refund = usize::from(old.presentation.is_some() && image.presentation.is_none()) * 1024;
        let encoded_upper_bound = self
            .encoded_upper_bound
            .checked_sub(old_len)
            .and_then(|bytes| bytes.checked_add(new_len))
            .and_then(|bytes| bytes.checked_add(extra))
            .and_then(|bytes| bytes.checked_sub(refund))
            .filter(|bytes| *bytes <= MAX_BODY_BYTES)
            .ok_or_else(|| invalid("incremental document byte budget exceeded"))?;
        let changed = self.base_image(key) != Some(&image);
        let node_indexes = if let Some(indexes) = &self.node_indexes {
            let mut indexes = indexes.replaced_using_metrics(
                key,
                Some(&old.node),
                Some(&image.node),
                false,
                public_metrics,
            )?;
            if public_metrics.is_none() && !Arc::ptr_eq(&old.node, &image.node) {
                indexes.set_projection(
                    key,
                    node_projection_metrics::measure_body(
                        self.base.asset,
                        self.schema_source(),
                        key.0,
                        &image.node,
                        &self.base.registry,
                        indexes
                            .node_compact_bytes(key)
                            .ok_or_else(|| invalid("replacement record metric missing"))?
                            as u64,
                        self.base
                            .environment
                            .as_ref()
                            .ok_or_else(|| invalid("replacement row environment missing"))?
                            .row_schema(),
                        self.signature_metrics
                            .as_ref()
                            .ok_or_else(|| invalid("record cache lookup missing"))?,
                        |_| Ok(()),
                    )?,
                )?;
            }
            indexes.update_presentation(
                key.0,
                old.presentation.is_some(),
                image.presentation.is_some(),
            )?;
            Some(indexes)
        } else {
            None
        };
        let members = self
            .node_tables
            .get(&key.0)
            .expect("checked graph node table");
        let (members, member_stats) = members
            .replace_exact(&key.1, &old, Arc::new(image), MemberBudget::UNRESTRICTED)
            .map_err(|_| invalid("node membership changed before the field transition"))?;
        let (node_tables, graph_stats) = self.node_tables.inserted(key.0, members);
        let (changed_nodes, change_stats) = if changed {
            self.changed_nodes.inserted(key, ())
        } else {
            self.changed_nodes.removed(&key)
        };
        let collection_edit_stats = member_stats
            .checked_add(graph_stats)
            .and_then(|s| s.checked_add(change_stats))
            .and_then(|s| {
                s.checked_add(
                    node_indexes
                        .as_ref()
                        .map_or(CollectionEditStats::default(), |i| i.work()),
                )
            })
            .map_err(|_| invalid("collection work count overflow"))?;
        let mut state = Self {
            base: self.base.clone(),
            node_tables,
            node_indexes,
            signature_metrics: self.signature_metrics.clone(),
            signature_native: self.signature_native,
            wires: self.wires.clone(),
            changed_nodes,
            collection_edit_stats,
            schema: self.schema,
            text_bytes,
            encoded_upper_bound,
            variables: self.variables.clone(),
            interfaces: self.interfaces.clone(),
            groups: self.groups.clone(),
            current_members: self.current_members.clone(),
            headers: self.headers.clone(),
            witness_shapes: self.witness_shapes.clone(),
            library_epoch: self.library_epoch.clone(),
            aux_native: self.aux_native,
            retained_native: 0,
        };
        state.refresh_retained_native()?;
        Ok(state)
    }
}
