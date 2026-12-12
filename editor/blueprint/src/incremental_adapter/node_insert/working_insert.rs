//! NodeInsert 变更记录、持久化校验与 Working 节点创建/回滚实现。

use super::*;
use crate::author_commands::NODE_CREATE_VARIABLE_ARGUMENT;
use cell_id::NamespacedIdGenerator;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NodeCreateBirth {
    pub(crate) command_id: cell_project::ProjectCommandId,
    pub(crate) source_cursor: cell_project::ProjectEditCursor,
}
impl NodeCreateBirth {
    pub(crate) fn from_context(context: &cell_project::ProjectDomainPrepareContext) -> Self {
        Self {
            command_id: context.command_id(),
            source_cursor: context.source_cursor(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct NodeInsert {
    pub(super) schema_version: u32,
    pub(super) asset: AssetId,
    pub(super) graph: SemanticRef,
    pub(super) node_insert: InsertImage,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InsertImage {
    pub(super) birth: NodeCreateBirth,
    pub(super) request: SemanticActionRequest,
    pub(super) node: NodeData,
    pub(super) presentation: Option<NodePresentation>,
    pub(super) before_count: usize,
    pub(super) previous: Option<NodeId>,
}
impl NodeInsert {
    pub(super) fn target(&self) -> Result<GraphTarget, ProjectCommandError> {
        let (owner, target) = parse_graph_target(&self.graph)
            .ok_or_else(|| invalid("insert requires complete graph Ref"))?;
        if owner != self.asset.into_raw() {
            return Err(invalid("insert owner differs"));
        }
        Ok(target)
    }
    pub(super) fn validate(&self, asset: AssetId) -> Result<(), ProjectCommandError> {
        if self.schema_version != 1 || self.asset != asset || json_len(self) > MAX_MOVE_DELTA_BYTES
        {
            return Err(invalid("insert identity/version/budget differs"));
        }
        let request = &self.node_insert.request;
        if request.target != self.graph
            || !matches!(
                request.operation.as_str(),
                "blueprint.node_create" | "blueprint.library_call_create"
            )
            || request.expected_revision.is_none()
            || request.dry_run
        {
            return Err(invalid("insert request binding differs"));
        }
        self.target()?;
        let node = &self.node_insert.node;
        if node.id != crate::project_adapter::confirmed_create_id(request, &self.node_insert.birth)?
        {
            return Err(invalid("insert deterministic birth differs"));
        }
        // Source-independent codec validation never authorizes a default or SDK
        // body. Both accepted transition and cold replay reconstruct it below
        // against the owning retained imports and the same semantic plan.
        node.validate().map_err(|e| invalid(e.to_string()))?;
        if self.node_insert.before_count >= DefinitionLimits::default().nodes
            || (self.node_insert.before_count == 0) != self.node_insert.previous.is_none()
            || self.node_insert.previous == Some(node.id)
        {
            return Err(invalid("insert stable order anchor differs"));
        }
        Ok(())
    }
}
/// Only the standalone Project Adapter calls this decoder. Embedded/Library
/// generic validation rejects node_insert instead of expanding their capabilities.
pub(crate) fn validate_persisted(
    asset: AssetId,
    delta: &serde_json::Value,
) -> Result<(), ProjectCommandError> {
    if json_len(delta) > MAX_MOVE_DELTA_BYTES {
        return Err(invalid("insert delta exceeds budget"));
    }
    let insert: NodeInsert =
        serde_json::from_value(delta.clone()).map_err(|e| invalid(e.to_string()))?;
    insert.validate(asset)?;
    cell_project::validate_domain_request(
        behavior::behavior_operation_schema_ref(),
        &insert.node_insert.request,
    )
}

impl Working {
    pub(in super::super) fn existing_member_paths_upper(
        &self,
        key: NodeKey,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        let members = self
            .node_tables
            .get(&key.0)
            .ok_or_else(|| invalid("field graph missing"))?;
        let member = members
            .replace_upper(&key.1)
            .map_err(|_| invalid("field member path missing"))?;
        let graph = self
            .node_tables
            .replace_value_upper(&key.0)
            .map_err(|_| invalid("field graph path missing"))?;
        member
            .checked_add(graph)
            .map_err(|_| invalid("field member paths overflow"))
    }

    pub(in super::super) fn common_field_paths_upper(
        &self,
        key: NodeKey,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        let upper = self
            .indexes()
            .payload_path_upper(key)?
            .checked_add(self.existing_member_paths_upper(key)?)
            .map_err(|_| invalid("public record paths overflow"))?;
        let insert = if self.changed_nodes.get(&key).is_some() {
            self.changed_nodes.replace_value_upper(&key)
        } else {
            self.changed_nodes.insert_value_upper()
        }
        .map_err(|_| invalid("public dirty path invalid"))?;
        let remove = self
            .changed_nodes
            .remove_upper(&key)
            .map_err(|_| invalid("public dirty removal invalid"))?;
        upper
            .checked_add(
                if insert.staged_shallow_bytes >= remove.staged_shallow_bytes {
                    insert
                } else {
                    remove
                },
            )
            .map_err(|_| invalid("public dirty path overflow"))
    }
    pub(in super::super) fn sequence_scalar_paths_upper(
        &self,
        graph: GraphId,
        prior: usize,
    ) -> Result<u64, ProjectCommandError> {
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("sequence scalar graph missing"))?;
        let grown = |height: usize, len: usize| {
            height
                .checked_add(prior)
                .zip(len.checked_add(prior))
                .ok_or_else(|| invalid("sequence scalar path growth overflow"))
        };
        let (height, len) = grown(members.lookup_height(), members.slot_count())?;
        let member = wire_state::map_operations_at::<
            NodeId,
            ordered_members::Slot<NodeId, NodeImage>,
        >(height, len, 0, 1, 0)?;
        let graph = self
            .node_tables
            .replace_value_upper(&graph)
            .map_err(|_| invalid("sequence scalar owner path missing"))?;
        let payloads = &self.indexes().payloads;
        let (height, len) = grown(payloads.height(), payloads.len())?;
        // Normally a public-field edit substitutes its cached metric. A
        // missing projection can first refresh the payload and then install
        // the projection on that same metric key.
        let metric =
            wire_state::map_operations_at::<NodeKey, NodeRecordMetrics>(height, len, 0, 2, 0)?;
        let (height, len) = grown(self.changed_nodes.height(), self.changed_nodes.len())?;
        let insert = wire_state::map_operations_at::<NodeKey, ()>(height, len, 1, 0, 0)?;
        let remove = wire_state::map_operations_at::<NodeKey, ()>(height, len, 0, 0, 1)?;
        node_budget::sum(&[
            member.retained_shallow_bytes,
            graph.retained_shallow_bytes,
            metric.retained_shallow_bytes,
            insert
                .retained_shallow_bytes
                .max(remove.retained_shallow_bytes),
            node_budget::caller_arc_shallow::<NodeImage>()?,
            node_budget::caller_arc_shallow::<NodeData>()?,
            node_budget::caller_arc_shallow::<Working>()?,
        ])
    }
    pub(in super::super) fn sequence_insert_paths_upper(
        &self,
        graph: GraphId,
        prior_steps: usize,
        prior_pins: usize,
        pins: usize,
        presentation: bool,
        parameter: Option<PortId>,
        reverse: bool,
    ) -> Result<u64, ProjectCommandError> {
        fn extent(
            height: usize,
            len: usize,
            growth: usize,
        ) -> Result<(usize, usize), ProjectCommandError> {
            height
                .checked_add(growth)
                .zip(len.checked_add(growth))
                .ok_or_else(|| invalid("sequence insertion path growth overflow"))
        }
        fn paths<K, V>(
            map: &PersistentAuthorMap<K, V>,
            growth: usize,
            inserts: usize,
            replaces: usize,
            removes: usize,
        ) -> Result<u64, ProjectCommandError> {
            let (height, len) = extent(map.height(), map.len(), growth)?;
            Ok(
                wire_state::map_operations_at::<K, V>(height, len, inserts, replaces, removes)?
                    .retained_shallow_bytes,
            )
        }
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("sequence insertion graph missing"))?;
        let (height, len) = extent(members.lookup_height(), members.slot_count(), prior_steps)?;
        let birth = usize::from(!reverse);
        let retirement = usize::from(reverse);
        // A valid NodeInsert addresses the tail. It mutates its own slot
        // and at most the immediately preceding live slot.
        let member = wire_state::map_operations_at::<
            NodeId,
            ordered_members::Slot<NodeId, NodeImage>,
        >(height, len, birth, 1 + retirement, 0)?
        .retained_shallow_bytes;
        let indexes = self.indexes();
        let graph_path = self
            .node_tables
            .replace_value_upper(&graph)
            .map_err(|_| invalid("sequence insertion owner path missing"))?
            .retained_shallow_bytes;
        let presentation = if presentation {
            indexes
                .presentation_path_upper(graph)?
                .retained_shallow_bytes
        } else {
            0
        };
        let parameter = if let Some(port) = parameter {
            let inner = indexes.parameter_consumers.get(&(graph, port));
            let (height, len) = extent(
                inner.map_or(0, |m| m.height()),
                inner.map_or(0, |m| m.len()),
                prior_steps,
            )?;
            let inner =
                wire_state::map_operations_at::<NodeId, ()>(height, len, birth, 0, retirement)?
                    .retained_shallow_bytes;
            let outer = paths(&indexes.parameter_consumers, prior_steps, 1, 0, retirement)?;
            node_budget::sum(&[inner, outer])?
        } else {
            0
        };
        // Reverse keeps the previously retained node body, payload metric
        // and retired identities. Only their live membership changes.
        node_budget::sum(&[
            member,
            graph_path,
            paths(&indexes.nodes, prior_steps, birth, retirement, 0)?,
            paths(
                &indexes.pins,
                prior_pins,
                birth * pins,
                retirement * pins,
                0,
            )?,
            paths(&indexes.payloads, prior_steps, birth, birth, 0)?,
            paths(&indexes.insertions, prior_steps, 1, 0, 0)?,
            paths(&self.changed_nodes, prior_steps, 1, 0, 0)?.max(paths(
                &self.changed_nodes,
                prior_steps,
                0,
                0,
                1,
            )?),
            presentation,
            parameter,
            node_budget::caller_arc_shallow::<Working>()?,
            if reverse {
                0
            } else {
                node_budget::caller_arc_shallow::<NodeImage>()?
            },
        ])
    }

    pub(in super::super) fn node_insert_paths_upper(
        &self,
        graph: GraphId,
        pins: usize,
        presentation: bool,
        key: Option<NodeId>,
        reverse: bool,
    ) -> Result<
        blueprint_definition::author_collections::CollectionAllocationUpper,
        ProjectCommandError,
    > {
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("allocation graph missing"))?;
        let complete = key.map(|node| (graph, node));
        let mut upper =
            self.indexes()
                .insertion_paths_upper(graph, pins, presentation, complete, reverse)?;
        let member = if reverse {
            members.retire_upper(&key.ok_or_else(|| invalid("inverse allocation node missing"))?)
        } else if let Some(node) =
            key.filter(|id| matches!(members.status(id), MemberStatus::Retired))
        {
            members.restore_upper(&node)
        } else {
            members.append_upper()
        }
        .map_err(|_| invalid("member allocation query invalid"))?;
        upper = upper
            .checked_add(member)
            .map_err(|_| invalid("member allocation overflow"))?;
        upper = upper
            .checked_add(
                self.node_tables
                    .replace_value_upper(&graph)
                    .map_err(|_| invalid("graph allocation query invalid"))?,
            )
            .map_err(|_| invalid("graph allocation overflow"))?;
        let changed = if let Some(node) = key {
            let key = (graph, node);
            // Before wire parsing, either outcome can be legal across canonical
            // rebasing. Bound both actual cached-tree operations, not a fake tree.
            let insertion = if self.changed_nodes.get(&key).is_some() {
                self.changed_nodes.replace_value_upper(&key)
            } else {
                self.changed_nodes.insert_value_upper()
            }
            .map_err(|_| invalid("changed insert allocation query invalid"))?;
            let removal = self
                .changed_nodes
                .remove_upper(&key)
                .map_err(|_| invalid("changed remove allocation query invalid"))?;
            if insertion.staged_shallow_bytes >= removal.staged_shallow_bytes {
                insertion
            } else {
                removal
            }
        } else {
            self.changed_nodes
                .insert_value_upper()
                .map_err(|_| invalid("changed allocation query invalid"))?
        };
        upper
            .checked_add(changed)
            .map_err(|_| invalid("changed allocation sum overflow"))
    }
    pub(in super::super) fn planned_node_insert(
        &self,
        target: GraphTarget,
        request: &SemanticActionRequest,
        birth: &NodeCreateBirth,
    ) -> Result<Option<(NodeData, Option<NodePresentation>)>, ProjectCommandError> {
        let GraphTarget::Definition { definition, graph } = target;
        let function_graph = *self
            .indexes()
            .function_graphs
            .get(&graph)
            .ok_or_else(|| invalid("create graph missing"))?;
        let planned = crate::project_adapter::planned_create_for_definition(
            self.schema_source(),
            &self.base.registry,
            request,
            function_graph,
            birth,
        )?;
        let Some(variable) = request.arguments.get(NODE_CREATE_VARIABLE_ARGUMENT) else {
            return Ok(planned);
        };
        let Some((node, presentation)) = planned else {
            return Err(invalid("variable access requires a variable node template"));
        };
        let SemanticValue::Reference(variable) = variable else {
            return Err(invalid("complete variable reference required"));
        };
        let document = self.base.asset.into_raw();
        let property = match node.template {
            NodeTemplate::GetVariable | NodeTemplate::SetVariable => NodeProperty::Variable(Some(
                behavior::member_id(variable, document, definition, "variables")?,
            )),
            NodeTemplate::GetLocal | NodeTemplate::SetLocal => {
                let (owner, local) =
                    crate::local_authoring::local_target(document, definition, variable)?;
                if owner != graph {
                    return Err(invalid("local variable belongs to a different graph"));
                }
                NodeProperty::Local(Some(local))
            }
            _ => return Err(invalid("variable access requires a variable node template")),
        };
        let mut view = blueprint_definition::SignatureNodeView::from(&node);
        view.property = &property;
        let expected = self.emit_signature_for(graph, view)?;
        let ids = NamespacedIdGenerator::new(*node.id.as_raw());
        let (configured, appearance) = crate::author_signature::configured_target(
            &node,
            presentation.as_ref(),
            property,
            expected,
            None,
            &|_, _| false,
            &mut |slot| Ok(ids.derive(format!("signature-pin/{slot}"))),
        )?;
        Ok(Some((
            configured,
            appearance.filter(|_| presentation.is_some()),
        )))
    }

    pub(in super::super) fn prepare_node_insert_capture(
        &self,
        asset: AssetId,
        revision: u64,
        request: &SemanticActionRequest,
        context: &cell_project::ProjectDomainPrepareContext,
        candidate: Option<&mut Option<Working>>,
        schema: &cell_project::ProjectDomainSchema,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        if !self.indexed_definition() {
            return Ok(None);
        }
        if context.asset() != asset {
            return Err(invalid("create context asset differs"));
        }
        let birth = NodeCreateBirth::from_context(context);
        let (owner, target) = parse_graph_target(&request.target)
            .ok_or_else(|| invalid("create requires complete graph Ref"))?;
        let GraphTarget::Definition { definition, graph } = target;
        if owner != asset.into_raw()
            || asset != self.base.asset
            || definition != self.base.document.definition().id
            || request.expected_revision != Some(revision)
            || request.dry_run
        {
            return Err(invalid("create request owner/author baseline differs"));
        }
        revision
            .checked_add(1)
            .ok_or_else(|| invalid("author revision exhausted"))?;
        cell_project::validate_domain_request(schema, request)?;
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("create graph missing"))?;
        let Some((node, presentation)) = self.planned_node_insert(target, request, &birth)? else {
            return Ok(None);
        };
        // Prepare is always fresh. Only replay of this exact accepted patch can
        // restore a retired collection slot and its retained exact value.
        if !matches!(members.status(&node.id), MemberStatus::Missing)
            || self.indexes().nodes.get(&node.id).is_some()
        {
            return Err(invalid("create request identity already known"));
        }
        let delta = NodeInsert {
            schema_version: 1,
            asset,
            graph: request.target.clone(),
            node_insert: InsertImage {
                birth,
                request: request.clone(),
                node,
                presentation,
                before_count: members.len(),
                previous: members.tail(),
            },
        };
        delta.validate(asset)?;
        capture_definition_candidate(candidate, self.apply_node_insert(&delta, false)?);
        let (diff, reverse_diff) = self.node_insert_diffs(&delta, revision)?;
        if json_len(&diff) + json_len(&reverse_diff) > MAX_MOVE_DIFF_BYTES {
            return Err(invalid("insert paired diff exceeds budget"));
        }
        Ok(Some(ProjectDomainDeltaResult {
            delta: json(&delta)?,
            diff,
            reverse_diff,
        }))
    }
    pub(super) fn node_insert_diffs(
        &self,
        delta: &NodeInsert,
        revision: u64,
    ) -> Result<(SemanticDiff, SemanticDiff), ProjectCommandError> {
        let target = delta.target()?;
        let image = &delta.node_insert;
        let editor = self.editor(&NodeImage {
            node: Arc::new(image.node.clone()),
            presentation: image.presentation.clone(),
        });
        let snapshot = BlueprintSemanticAdapter::new_for_graph(
            delta.asset.into_raw(),
            target,
            revision + 1,
            &editor,
            &self.base.registry,
        )
        .author_node_family_snapshot(self.schema_source(), &image.node)
        .ok_or_else(|| invalid("inserted node family absent"))?;
        let empty = cell_semantics::SemanticSnapshot::new(snapshot.domain.clone(), revision);
        let mut forward = cell_semantics::diff_complete_snapshots(&empty, &snapshot)
            .map_err(|e| invalid(e.to_string()))?;
        let mut reverse = cell_semantics::diff_complete_snapshots(&snapshot, &empty)
            .map_err(|e| invalid(e.to_string()))?;
        // 正反 Diff 各追加固定四项，按需预留，避免几百条历史累计保留翻倍空槽。
        forward.changes.reserve_exact(4);
        reverse.changes.reserve_exact(4);
        let node_ref = node_semantic_ref(delta.asset.into_raw(), target, image.node.id);
        let anchor = serde_json::json!({"previous":image.previous,"next":null});
        for (property, value) in [
            ("behavior.node_record", json(&image.node)?),
            ("behavior.node_presentation", json(&image.presentation)?),
            ("behavior.node_order_anchor", anchor),
        ] {
            let value = SemanticValue::Text(value.to_string());
            forward.changes.push(SemanticChange::PropertyChanged {
                target: node_ref.clone(),
                property: name(property),
                before: None,
                after: Some(value.clone()),
            });
            reverse.changes.insert(
                0,
                SemanticChange::PropertyChanged {
                    target: node_ref.clone(),
                    property: name(property),
                    before: Some(value),
                    after: None,
                },
            );
        }
        forward.changes.push(SemanticChange::PropertyChanged {
            target: delta.graph.clone(),
            property: name("blueprint.node_count"),
            before: Some(SemanticValue::Integer(image.before_count as i64)),
            after: Some(SemanticValue::Integer(image.before_count as i64 + 1)),
        });
        reverse.changes.push(SemanticChange::PropertyChanged {
            target: delta.graph.clone(),
            property: name("blueprint.node_count"),
            before: Some(SemanticValue::Integer(image.before_count as i64 + 1)),
            after: Some(SemanticValue::Integer(image.before_count as i64)),
        });
        Ok((forward, reverse))
    }
    pub(in super::super) fn apply_node_insert(
        &self,
        delta: &NodeInsert,
        reverse: bool,
    ) -> Result<Self, ProjectCommandError> {
        if !self.indexed_definition() {
            return Err(invalid("node insert only supports standalone programs"));
        }
        delta.validate(self.base.asset)?;
        let target = delta.target()?;
        let GraphTarget::Definition { definition, graph } = target;
        if definition != self.base.document.definition().id {
            return Err(invalid("insert definition differs"));
        }
        let members = self
            .node_tables
            .get(&graph)
            .ok_or_else(|| invalid("insert graph missing"))?;
        let image = &delta.node_insert;
        let key = (graph, image.node.id);
        let planned = self
            .planned_node_insert(target, &image.request, &image.birth)?
            .ok_or_else(|| invalid("insert cannot change owning import metadata"))?;
        if !exact_json_eq(&planned.0, &image.node)
            || !exact_json_eq(&planned.1, &image.presentation)
        {
            return Err(invalid("insert node differs from owning rules"));
        }
        if image.node.template.has_dynamic_signature() {
            self.current_node_signature_lookup(graph, &image.node)?
                .validate_node_signature(graph, &image.node)
                .map_err(|e| invalid(e.to_string()))?;
        }
        self.check_node_raw_domain(&image.node)?;
        let expected_image = NodeImage {
            node: Arc::new(image.node.clone()),
            presentation: image.presentation.clone(),
        };
        let tail = members.tail();
        let digest =
            db::BlobId::for_bytes(&serde_json::to_vec(delta).map_err(|e| invalid(e.to_string()))?);
        if self
            .indexes()
            .insertions
            .get(&key)
            .is_some_and(|known| *known != digest)
        {
            return Err(invalid("insert differs from the retained accepted patch"));
        }
        let mut indexes = self.indexes().clone();
        let (members, work) = if reverse {
            if members.len() != image.before_count + 1
                || tail != Some(image.node.id)
                || members.previous(&key.1) != Some(&image.previous)
                || members.get(&image.node.id) != Some(&expected_image)
                || self.indexes().references.get(&key).copied().unwrap_or(0) != 0
            {
                return Err(invalid(
                    "insert inverse current value/order/references differ",
                ));
            }
            indexes = indexes.replaced(key, Some(&image.node), None, false)?;
            members
                .retire_exact(&image.node.id, &expected_image, MemberBudget::UNRESTRICTED)
                .map_err(|_| invalid("insert inverse member differs"))?
        } else {
            if members.len() != image.before_count || tail != image.previous {
                return Err(invalid("insert current stable anchor differs"));
            }
            let restore = matches!(members.status(&image.node.id), MemberStatus::Retired);
            if restore
                && (self.indexes().insertions.get(&key) != Some(&digest)
                    || members.previous(&key.1) != Some(&image.previous))
            {
                return Err(invalid(
                    "retired insert has no exact accepted patch/order proof",
                ));
            }
            indexes = indexes.replaced(key, None, Some(&image.node), restore)?;
            indexes.set_projection(
                key,
                super::node_projection_metrics::measure_body(
                    self.base.asset,
                    self.schema_source(),
                    key.0,
                    &image.node,
                    &self.base.registry,
                    indexes
                        .node_compact_bytes(key)
                        .ok_or_else(|| invalid("insert record metric missing"))?
                        as u64,
                    self.base
                        .environment
                        .as_ref()
                        .ok_or_else(|| invalid("insert row environment missing"))?
                        .row_schema(),
                    self.signature_metrics
                        .as_ref()
                        .ok_or_else(|| invalid("insert cache lookup missing"))?,
                    |_| Ok(()),
                )?,
            )?;
            match members.status(&image.node.id) {
                MemberStatus::Missing => members.append_new(
                    image.node.id,
                    Arc::new(expected_image.clone()),
                    MemberBudget::UNRESTRICTED,
                ),
                MemberStatus::Retired => members.restore_exact(
                    &image.node.id,
                    Arc::new(expected_image.clone()),
                    MemberBudget::UNRESTRICTED,
                ),
                _ => return Err(invalid("insert node already live")),
            }
            .map_err(|_| invalid("insert member freshness/exact restoration differs"))?
        };
        indexes.bind_insert(key, digest)?;
        let text = node_text(&image.node);
        let text_bytes = if reverse {
            self.text_bytes.checked_sub(text)
        } else {
            self.text_bytes.checked_add(text)
        }
        .filter(|n| *n <= DefinitionLimits::default().text_bytes)
        .ok_or_else(|| invalid("insert text budget exceeded"))?;
        // Exact pretty expansion of the local node and optional map entry at
        // the standalone codec's fixed indentation; independent of all other
        // members and stable after canonical Save/cold reconstruction.
        let body = serde_json::to_string_pretty(&image.node).map_err(|e| invalid(e.to_string()))?;
        let mut contribution = body.len()
            + body.bytes().filter(|b| *b == b'\n').count() * 16
            + if image.before_count == 0 { 32 } else { 18 };
        if let Some(presentation) = &image.presentation {
            let before_presentations = self
                .indexes()
                .presentations
                .get(&graph)
                .copied()
                .ok_or_else(|| invalid("insert presentation count absent"))?
                .checked_sub(usize::from(reverse))
                .ok_or_else(|| invalid("inverse presentation count differs"))?;
            let body =
                serde_json::to_string_pretty(presentation).map_err(|e| invalid(e.to_string()))?;
            let key = serde_json::to_string(&image.node.id).map_err(|e| invalid(e.to_string()))?;
            contribution = contribution
                .checked_add(
                    body.len()
                        + body.bytes().filter(|b| *b == b'\n').count() * 18
                        + key.len()
                        + if before_presentations == 0 { 38 } else { 22 },
                )
                .ok_or_else(|| invalid("insert byte contribution overflow"))?;
        }
        indexes.update_presentation(
            graph,
            reverse && image.presentation.is_some(),
            !reverse && image.presentation.is_some(),
        )?;
        let encoded_upper_bound = if reverse {
            self.encoded_upper_bound.checked_sub(contribution)
        } else {
            self.encoded_upper_bound.checked_add(contribution)
        }
        .filter(|n| *n <= MAX_BODY_BYTES)
        .ok_or_else(|| invalid("insert document byte budget exceeded"))?;
        let (node_tables, graph_work) = self.node_tables.inserted(graph, members);
        let changed = if reverse {
            self.base_image(key).is_some()
        } else {
            self.base_image(key) != Some(&expected_image)
        };
        let (changed_nodes, changed_work) = if changed {
            self.changed_nodes.inserted(key, ())
        } else {
            self.changed_nodes.removed(&key)
        };
        let index_work = indexes.work();
        let mut state = Self {
            node_tables,
            node_indexes: Some(indexes),
            changed_nodes,
            text_bytes,
            encoded_upper_bound,
            collection_edit_stats: work
                .checked_add(graph_work)
                .and_then(|w| w.checked_add(changed_work))
                .and_then(|w| w.checked_add(index_work))
                .map_err(|_| invalid("insert collection work overflow"))?,
            ..self.clone()
        };
        state.refresh_retained_native()?;
        Ok(state)
    }
}
