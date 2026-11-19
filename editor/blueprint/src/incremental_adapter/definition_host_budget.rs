//! Additional checked work and temporary ownership of validated Slot/Host
//! consumers. Uses the same actual reverse maps as validate_affected_host.
use super::*;
use cell_project::ProjectDomainTypedActionUpperBound as Upper;

use crate::attachment_working::HostCheckQuote;
impl BlueprintWorkingDefinition {
    pub(crate) fn host_quote_for_binding(
        &self,
        b: BindingId,
    ) -> Result<HostCheckQuote, ProjectCommandError> {
        let mut q = HostCheckQuote::default();
        q.key()?;
        q.add(256, 256, 2)?;
        let state = &self.state;
        let headers = state
            .headers
            .as_ref()
            .ok_or_else(|| invalid("host quote requires current headers"))?;
        if let Some(set) = headers.metadata.consumers(DeclKey::Binding(b)) {
            set.try_visit_borrowed(|k, _| {
                q.add(128, 0, 0)?;
                if let DeclKey::Handler(id) = k {
                    let h = state
                        .current_members
                        .handler(*id)
                        .ok_or_else(|| invalid("host quote handler absent"))?;
                    let e = state
                        .current_members
                        .event(h.event)
                        .ok_or_else(|| invalid("host quote event absent"))?;
                    let shape = self
                        .record_shape(&crate::BlueprintDefinitionRecordKey::Event(e.id))
                        .ok_or_else(|| invalid("host quote event profile absent"))?;
                    let target_vec = e
                        .parameters
                        .len()
                        .checked_mul(size_of::<EventParameterSpec>() + 64)
                        .ok_or_else(|| invalid("event parameter extent"))?
                        as u64;
                    let temp = node_budget::sum(&[target_vec, shape.compact_bytes, 256])?;
                    // The actual returned UI host signature plus equality walk;
                    // callback work for a different/new schema is additional.
                    q.add(2 * temp, temp, 1)?;
                }
                Ok::<_, ProjectCommandError>(())
            })?;
        }
        let u = state
            .indexes()
            .declaration_users
            .as_ref()
            .ok_or_else(|| invalid("host quote current node users absent"))?;
        if let Some(set) = u.contexts(b) {
            set.try_visit_borrowed(|(g, n), _| {
                q.key()?;
                let row = self
                    .record_shape(&crate::BlueprintDefinitionRecordKey::Node(*g, *n))
                    .ok_or_else(|| invalid("library call profile absent"))?;
                let lookup = self.library_imports().iter().try_fold(0u64, |n, l| {
                    node_budget::sum(&[
                        n,
                        l.library.functions.len() as u64 * 128,
                        l.library.types.len() as u64 * 128,
                    ])
                })?;
                q.add(node_budget::sum(&[lookup, row.compact_bytes, 256])?, 256, 2)
            })?;
        }
        if let Some(set) = u.refs(DeclKey::Binding(b)) {
            set.try_visit_borrowed(|(g, n), _| {
                let Some(row) = state.node_tables.get(g).and_then(|m| m.get(n)) else {
                    return Err(invalid("binding quote node absent"));
                };
                q.add(128, 0, 0)?;
                if row.node.template == NodeTemplate::GetBinding {
                    let graph = state
                        .wires
                        .as_ref()
                        .and_then(|w| w.graph_if_present(*g))
                        .ok_or_else(|| invalid("getter quote wires absent"))?;
                    for (i, p) in row.node.pins.iter().enumerate() {
                        q.add(128, 0, 0)?;
                        if row.node.pin(i).is_some_and(|p| p.id == "out")
                            && let Some(a) = graph.outgoing.get(&(*n, *p))
                        {
                            a.edges.try_visit_borrowed(|e, _| {
                                let s = self
                                    .record_shape(&crate::BlueprintDefinitionRecordKey::Node(
                                        *g, e.to_node,
                                    ))
                                    .ok_or_else(|| invalid("query quote node missing"))?;
                                q.add(node_budget::sum(&[s.compact_bytes, 128])?, 128, 1)
                            })?;
                        }
                    }
                }
                Ok(())
            })?;
        }
        Ok(q)
    }
}
impl BlueprintWorkingDefinition {
    pub(crate) fn visit_event_handler_fee(
        &self,
        id: EventId,
        mut visit: impl FnMut(&EventHandlerDeclaration) -> Result<(), ProjectCommandError>,
    ) -> Result<(), ProjectCommandError> {
        if let Some(s) = self
            .state
            .headers
            .as_ref()
            .and_then(|h| h.metadata.consumers(DeclKey::Event(id)))
        {
            s.try_visit_borrowed(|key, _| {
                if let DeclKey::Handler(h) = key {
                    visit(
                        self.handler_row(*h)
                            .ok_or_else(|| invalid("handler source profile missing"))?,
                    )?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}
