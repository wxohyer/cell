//! Borrowed, owner-bound incidence reads for the composed Attachment
//! validator. A new edge validates only the getter it actually reaches.
use super::*;
type Result<T> = std::result::Result<T, ProjectCommandError>;
impl BlueprintWorkingDefinition {
    pub(crate) fn seq_host_node(&self, g: GraphId, n: NodeId) -> Option<&NodeData> {
        self.state
            .node_tables
            .get(&g)?
            .get(&n)
            .map(|x| x.node.as_ref())
    }
    pub(crate) fn seq_edge_exists(
        &self,
        g: GraphId,
        a: NodeId,
        b: BlueprintPinId,
        c: NodeId,
        d: BlueprintPinId,
    ) -> bool {
        self.state
            .wires
            .as_ref()
            .and_then(|w| w.graph_if_present(g))
            .and_then(|w| {
                w.edges.get(&wire_state::EdgeKey {
                    from_node: a,
                    from_pin: b,
                    to_node: c,
                    to_pin: d,
                })
            })
            .is_some()
    }
    pub(crate) fn seq_getter_edge(
        &self,
        g: GraphId,
        a: NodeId,
        b: BlueprintPinId,
        c: NodeId,
        d: BlueprintPinId,
    ) -> Option<(BindingId, HostOperation)> {
        if !self.seq_edge_exists(g, a, b, c, d) {
            return None;
        }
        let from = self.seq_host_node(g, a)?;
        let to = self.seq_host_node(g, c)?;
        if from.template != NodeTemplate::GetBinding || to.template != NodeTemplate::HostQuery {
            return None;
        }
        let NodeProperty::Binding(Some(binding)) = from.property else {
            return None;
        };
        let NodeProperty::HostCall(call) = &to.property else {
            return None;
        };
        let op = call.operation?;
        if !matches!(
            op,
            HostOperation::UiGetText | HostOperation::UiGetValue | HostOperation::UiPlotGetViewport
        ) {
            return None;
        }
        (from.pin(from.pin_index(b)?)?.id == "out" && to.pin(to.pin_index(d)?)?.id == "target")
            .then_some((binding, op))
    }
    pub(crate) fn seq_getter_edges(
        &self,
        g: GraphId,
        n: NodeId,
        outgoing: bool,
        mut visit: impl FnMut(NodeId, BlueprintPinId, NodeId, BlueprintPinId) -> Result<()>,
    ) -> Result<()> {
        let Some(node) = self.seq_host_node(g, n) else {
            return Ok(());
        };
        let graph = self
            .state
            .wires
            .as_ref()
            .and_then(|w| w.graph_if_present(g))
            .ok_or_else(|| invalid("missing composed graph adjacency"))?;
        let (role, index) = if outgoing {
            ("out", &graph.outgoing)
        } else {
            ("target", &graph.incoming)
        };
        for (i, p) in node.pins.iter().enumerate() {
            if node.pin(i).is_some_and(|p| p.id == role)
                && let Some(rows) = index.get(&(n, *p))
            {
                rows.edges.try_visit_borrowed(|e, _| {
                    visit(e.from_node, e.from_pin, e.to_node, e.to_pin)
                })?;
            }
        }
        Ok(())
    }
    /// Per-real-node allowance for selected Host/Library validation. The
    /// complete prepared host catalog remains paid for a HostCall, together
    /// with the immutable type/publication metadata it can consult.
    pub(crate) fn seq_host_unit(
        &self,
        host: bool,
        library: bool,
    ) -> Result<cell_project::ProjectDomainTypedActionUpperBound> {
        let mut u = cell_project::ProjectDomainTypedActionUpperBound::default();
        if host {
            let c = self.component_host_catalog_bound()?;
            u.work_units = c.work_units;
            u.staged_bytes = c.staged_bytes;
            u.resident_bytes = c.resident_bytes;
        }
        if host || library {
            let c = self.state.current_published_metadata_size()?.shape;
            u.work_units = node_budget::sum(&[
                u.work_units,
                c.compact_bytes * 4,
                c.fields * 16,
                c.items * 16,
                256,
            ])?;
        }
        Ok(u)
    }
}
impl BlueprintWorkingDefinition {
    pub(crate) fn seq_library_check<'a, R: 'a, L: 'a>(
        &self,
        g: GraphId,
        n: NodeId,
        resource: impl Fn(BindingId) -> Option<&'a R>,
        local: impl Fn(BindingId) -> Option<&'a L>,
        host: &impl crate::behavior::BehaviorHost<R, L>,
    ) -> Result<()> {
        if let Some(node) = self.seq_host_node(g, n) {
            crate::behavior::validate_library_node_target(
                self.state.schema_source(),
                node,
                resource,
                local,
                host,
            )?;
        }
        Ok(())
    }
}
