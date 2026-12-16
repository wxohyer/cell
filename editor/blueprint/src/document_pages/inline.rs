//! Bridge from an indexed inline Definition to the same graph pages as Program.
//! The owner validates the host and slot on open and retains authority over
//! attachment inventory, source changes, and the compact/paged boundary.
use super::*;
mod sequence;
use crate::BlueprintDefinitionRecordKey as Key;
use blueprint_definition::{BehaviorSlot, BlueprintDefinition};
use cell_project::ProjectDomainDeltaResult;

/// Compact attachments are bounded in both dimensions. A small node set
/// with many routes or connections must still use paged topology.
#[derive(Clone, Copy)]
pub struct InlineGraphSize {
    nodes: usize,
    topology: usize,
}

impl InlineGraphSize {
    pub fn measure(definition: &BlueprintDefinition) -> Self {
        Self {
            nodes: definition.graphs.iter().map(|g| g.data.nodes.len()).sum(),
            topology: definition
                .graphs
                .iter()
                .map(|g| topology::count(&g.data))
                .sum(),
        }
    }

    pub fn compact(self, node_threshold: usize) -> bool {
        self.nodes <= node_threshold && self.topology <= topology::INLINE
    }
}

pub struct InlineGraphEdit {
    pub definition: BlueprintWorkingDefinition,
    pub result: ProjectDomainDeltaResult,
    pub splices: Vec<ProjectDocumentPageSplice>,
    pub encoded_len: usize,
    pub size: InlineGraphSize,
    pub rebuild_attachment: bool,
    pub inventory_changed: bool,
}

impl BlueprintWorkingDefinition {
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_inline_graph_pages<R, L>(
        &self,
        revision: u64,
        request: &SemanticActionRequest,
        context: &ProjectDomainPrepareContext,
        pages: &ProjectDocumentPages,
        shell: &BlueprintDefinition,
        slot: &BehaviorSlot<R, L>,
        host: &impl crate::behavior::BehaviorHost<R, L>,
        encoded_len: usize,
        extra_indent: usize,
        size: InlineGraphSize,
    ) -> Result<Option<InlineGraphEdit>> {
        if !matches!(
            request.operation.as_str(),
            "behavior.graph_actions"
                | "blueprint.node_create"
                | "blueprint.node_delete"
                | "blueprint.nodes_delete"
                | "blueprint.node_move"
                | "blueprint.nodes_move"
                | "blueprint.property_set"
                | "blueprint.library_error_mode"
                | "blueprint.pin_connect"
                | "blueprint.pin_disconnect"
        ) || request.arguments.contains_key("blueprint.connect_pin")
        {
            return Ok(None);
        }
        crate::attachment_authoring::validate_paged_attachment_request(revision, request)?;
        if context.asset() != self.asset() || shell.id != self.id() {
            return Err(invalid("inline graph edit owner differs"));
        }
        let (mut result, next, noop) = if request.operation.as_str() == "behavior.graph_actions" {
            let Some((result, next)) = self.prepare_inline_sequence(revision, request, context)?
            else {
                return Ok(None);
            };
            let noop = result.diff.changes.is_empty() && result.reverse_diff.changes.is_empty();
            (result, next, noop)
        } else {
            let Some(prepared) = self.prepare_with_candidate(revision, request, Some(context))?
            else {
                return Ok(None);
            };
            let noop = prepared.is_verified_noop(self);
            let (result, next) = prepared.into_parts();
            (result, next, noop)
        };
        if noop {
            result.delta = serde_json::Value::Null;
            return Ok(Some(InlineGraphEdit {
                definition: next,
                result,
                splices: vec![],
                encoded_len,
                size,
                rebuild_attachment: false,
                inventory_changed: false,
            }));
        }
        let keys = self.changed_record_keys(&result.delta)?;
        let mut owner = None;
        let mut nodes = BTreeMap::new();
        let mut topology = false;
        let mut inventory_changed = false;
        for &key in &keys {
            let g = match key {
                Key::Node(g, id) | Key::Presentation(g, id) => {
                    nodes.insert(id, None);
                    g
                }
                Key::Wire(g, ..)
                | Key::Comment(g, _)
                | Key::Group(g, _)
                | Key::GroupPins(g, _)
                | Key::Route(g, _) => {
                    topology = true;
                    g
                }
                Key::Event(id) => {
                    next.validate_event_host_users(id, |binding| slot.targets.get(&binding), host)?;
                    inventory_changed = true;
                    continue;
                }
                Key::Handler(id) if next.handler_row(id).is_none() => {
                    inventory_changed = true;
                    continue;
                }
                _ => return Ok(None),
            };
            if owner.replace(g).is_some_and(|old| old != g) {
                return Err(invalid("inline change spans multiple graphs"));
            }
        }
        let graph = owner.ok_or_else(|| invalid("missing inline graph effect"))?;
        let target = GraphTarget::Definition {
            definition: self.id(),
            graph,
        };
        let before = self
            .graph(target)
            .ok_or_else(|| invalid("missing current graph"))?;
        let after = next
            .graph(target)
            .ok_or_else(|| invalid("missing candidate graph"))?;
        let size = InlineGraphSize {
            nodes: size
                .nodes
                .checked_sub(before.node_count())
                .and_then(|n| n.checked_add(after.node_count()))
                .ok_or_else(|| invalid("inline node inventory mismatch"))?,
            topology: size
                .topology
                .checked_sub(topology::working_count(&before))
                .and_then(|n| n.checked_add(topology::working_count(&after)))
                .ok_or_else(|| invalid("inline topology inventory mismatch"))?,
        };
        let mut validate_text = false;
        for &key in &keys {
            if let Key::Node(_, id) = key
                && let Some(node) = after.node(id)
            {
                validate_text = true;
                next.validate_host_row(graph, id, host)?;
                crate::behavior::validate_library_node_target(
                    shell,
                    node,
                    |id| slot.resources.get(&id),
                    |id| slot.targets.get(&id),
                    host,
                )?;
            }
        }
        if validate_text {
            let text = slot
                .initial_values
                .values()
                .fold(next.attachment_text_bytes()?, |size, value| {
                    size.saturating_add(value.text_bytes())
                });
            if text > DefinitionLimits::default().text_bytes {
                return Err(budget("inline Definition and slot exceed text limit"));
            }
        }
        let contribution = |definition: &Self, graph: &BlueprintWorkingGraph| -> Result<i128> {
            let bytes = definition
                .attachment_encoded_upper()
                .ok_or_else(|| invalid("unindexed inline graph"))?;
            let lines = if extra_indent == 0 {
                0
            } else {
                definition.graph_edit_lines(graph, &keys)?
            };
            Ok(bytes as i128 + i128::from(lines) * extra_indent as i128)
        };
        let encoded_len = usize::try_from(
            encoded_len as i128 + contribution(&next, &after)? - contribution(self, &before)?,
        )
        .map_err(|_| budget("inline graph length overflow"))?;
        // A compact record or a boundary crossing replaces just the
        // attachment. Its host and the indexed candidate remain shared.
        if pages.groups.is_empty() {
            result.delta = serde_json::Value::Null;
            return Ok(Some(InlineGraphEdit {
                definition: next,
                result,
                splices: vec![],
                encoded_len,
                size,
                rebuild_attachment: true,
                inventory_changed,
            }));
        }
        let mut splices = Vec::new();
        let mut records = topology::Edits::default();
        if topology {
            edit_graph(
                self.asset(),
                pages,
                Some(&before),
                Some(&after),
                &mut records,
                &mut splices,
            )?;
        }
        if after.node_count() > before.node_count() {
            let mut ordinal = match before.tail_node() {
                Some(tail) => {
                    graph_updates::tail_ordinal(self.asset(), &pages.groups, graph, tail)?
                        .checked_add(1)
                        .ok_or_else(|| budget("graph order exhausted"))?
                }
                None => 0,
            };
            for id in after.appended_nodes(&before)? {
                *nodes
                    .get_mut(&id)
                    .ok_or_else(|| invalid("missing inserted row"))? = Some(ordinal);
                let Some(next_ordinal) = ordinal.checked_add(1) else {
                    return Ok(None); // ordinary writer can renumber the graph
                };
                ordinal = next_ordinal;
            }
        }
        edit_nodes(
            self.asset(),
            pages,
            &[GraphNodeEdits {
                graph,
                before: Some(before),
                after: Some(after),
                nodes,
            }],
            &mut splices,
        )?;
        records.splice(self.asset(), &pages.groups, &mut splices)?;
        if splices.is_empty() {
            return Err(invalid("inline edit did not change any page"));
        }
        // Project stores page splices, not a second representation of the edit.
        result.delta = serde_json::Value::Null;
        Ok(Some(InlineGraphEdit {
            definition: next,
            result,
            splices,
            encoded_len,
            size,
            rebuild_attachment: false,
            inventory_changed,
        }))
    }
}

impl BlueprintWorkingDefinition {
    /// First promotion has no existing node ranges. Borrow author rows in
    /// business order and sort only the page descriptors by stable identity.
    pub fn initial_inline_pages(&self) -> Result<(Vec<GraphId>, Vec<ProjectDocumentPageGroup>)> {
        let mut order = Vec::new();
        let mut views = Vec::new();
        for target in self.graph_targets() {
            let GraphTarget::Definition { graph, .. } = target;
            order.push(graph);
            views.push((
                graph,
                self.graph(target)
                    .ok_or_else(|| invalid("missing indexed graph"))?,
            ));
        }
        views.sort_unstable_by_key(|(id, _)| *id);
        let mut pages = Vec::new();
        let mut rows = Vec::new();
        let mut records = topology::Edits::default();
        for (graph, view) in &views {
            pages.push(topology::working_header(
                self.asset(),
                view,
                topology::needs_split(view),
            )?);
            records.working(None, Some(view), false)?;
            for (ordinal, node) in view.nodes().enumerate() {
                rows.push(NodeRow {
                    graph: *graph,
                    ordinal: ordinal as u32,
                    node,
                    presentation: view.node_presentation_override(node.id),
                });
            }
        }
        rows.sort_unstable_by_key(|r| r.node.id);
        pages.extend(encode_nodes(self.asset(), rows.into_iter())?);
        let mut splices = Vec::new();
        records.splice(self.asset(), &[], &mut splices)?;
        pages.extend(splices.into_iter().flat_map(|s| s.insert));
        Ok((order, pages))
    }
}
