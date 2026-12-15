//! Bridge from an indexed inline Definition to the same graph pages as Program.
//! The owner validates the host and slot on open and retains authority over
//! attachment inventory, source changes, and the compact/paged boundary.
use super::*;
use crate::BlueprintDefinitionRecordKey as Key;
use blueprint_definition::{BehaviorSlot, BlueprintDefinition};
use cell_project::ProjectDomainDeltaResult;

pub struct InlineGraphEdit {
    pub definition: BlueprintWorkingDefinition,
    pub result: ProjectDomainDeltaResult,
    pub splices: Vec<ProjectDocumentPageSplice>,
    pub encoded_len: usize,
    pub node_count: usize,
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
        node_count: usize,
    ) -> Result<Option<InlineGraphEdit>> {
        if !matches!(
            request.operation.as_str(),
            "blueprint.node_create"
                | "blueprint.node_delete"
                | "blueprint.nodes_delete"
                | "blueprint.node_move"
                | "blueprint.nodes_move"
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
        let Some(prepared) = self.prepare_with_candidate(revision, request, Some(context))? else {
            return Ok(None);
        };
        let noop = prepared.is_verified_noop(self);
        let (mut result, next) = prepared.into_parts();
        if noop {
            result.delta = serde_json::Value::Null;
            return Ok(Some(InlineGraphEdit {
                definition: next,
                result,
                splices: vec![],
                encoded_len,
                node_count,
            }));
        }
        let keys = self.changed_record_keys(&result.delta)?;
        let mut owner = None;
        let mut nodes = BTreeMap::new();
        let mut topology = false;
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
                // Declarations (including event entry and handler closures)
                // also change the owner's inventory page.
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
        let node_count = node_count
            .checked_sub(before.node_count())
            .and_then(|n| n.checked_add(after.node_count()))
            .ok_or_else(|| invalid("inline node inventory mismatch"))?;
        let mut splices = Vec::new();
        if topology {
            edit_graph(
                self.asset(),
                pages,
                Some(&before),
                Some(&after),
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
                next.validate_host_row(graph, id, host)?;
                let node = after.node(id).ok_or_else(|| invalid("missing new node"))?;
                crate::behavior::validate_library_node_target(
                    shell,
                    node,
                    |id| slot.resources.get(&id),
                    |id| slot.targets.get(&id),
                    host,
                )?;
                *nodes
                    .get_mut(&id)
                    .ok_or_else(|| invalid("missing inserted row"))? = Some(ordinal);
                let Some(next_ordinal) = ordinal.checked_add(1) else {
                    return Ok(None); // ordinary writer can renumber the graph
                };
                ordinal = next_ordinal;
            }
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
            node_count,
        }))
    }
}
