//! Allocation-free pre-prepare reservation from the same bounded payload rows.
use super::*;
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PreparedProgramCost {
    pub index_bytes: usize,
    pub bytecode_bytes: usize,
    pub scratch_bytes: usize,
    pub source_backing_bytes: usize,
}
impl PreparedProgram {
    pub fn preflight_cost(
        program: &CompiledProgram,
        index_limit: usize,
        scratch_limit: usize,
    ) -> Result<PreparedProgramCost, String> {
        let scratch_bytes =
            scratch::preflight(program, scratch_limit.min(MAX_PREPARED_SCRATCH_BYTES))?;
        let source_backing_bytes = program.type_source_bytes()?;
        let mut budget = IndexBudget {
            bytes: 0,
            limit: index_limit.min(MAX_PREPARED_INDEX_BYTES),
        };
        budget.charge(std::mem::size_of::<Self>() + 64)?;
        budget.charge(source_backing_bytes)?;
        budget.rows::<(HostOperation, Vec<usize>)>(program.required_specs.len(), 0)?;
        budget.rows::<Arc<Graph>>(program.graphs.len(), 0)?;
        let mut seen = [0usize; 64];
        let mut count = 0;
        let mut nodes = 0;
        let mut pins = 0;
        for graph in program.graphs.values() {
            graph_cost(
                program,
                graph,
                &mut budget,
                &mut seen,
                &mut count,
                &mut nodes,
                &mut pins,
                1,
            )?;
        }
        for entry in program.entries.values() {
            budget.rows::<(EntryKey, Arc<EntryDirectory>)>(1, entry.node.len())?;
            budget.rows::<EntryPort>(
                entry.inputs.len() + entry.outputs.len(),
                entry
                    .inputs
                    .iter()
                    .chain(&entry.outputs)
                    .map(|p| p.name.len() + 64)
                    .sum(),
            )?;
            budget.rows::<(GraphId, PortId, ValueType)>(entry.inputs.len(), 0)?;
        }
        budget
            .rows::<(GraphId, HashMap<NodeId, SourceLocation>)>(program.sources.nodes.len(), 0)?;
        let text = program.sources.nodes.keys().map(|key| key.1.len()).sum();
        budget.rows::<(NodeId, SourceLocation)>(program.sources.nodes.len(), text)?;
        budget.rows::<(DebugSite, SourceLocation)>(program.sources.nodes.len(), text)?;
        budget.rows::<(DebugPinSite, PinKey, SourceLocation, usize, Vec<usize>)>(
            program.sources.pins.len(),
            program
                .sources
                .pins
                .keys()
                .map(|k| k.1.len() + k.2.len())
                .sum(),
        )?;
        let bytecode_bytes = crate::vm::estimate_bytecode_preflight_bytes(program);
        budget.charge(bytecode_bytes)?;
        Ok(PreparedProgramCost {
            index_bytes: budget.bytes,
            bytecode_bytes,
            scratch_bytes,
            source_backing_bytes,
        })
    }
}
fn graph_cost(
    program: &CompiledProgram,
    graph: &Arc<Graph>,
    budget: &mut IndexBudget,
    seen: &mut [usize; 64],
    count: &mut usize,
    nodes: &mut usize,
    pins: &mut usize,
    depth: usize,
) -> Result<(), String> {
    if depth > 64 {
        return Err("prepared graph depth budget exceeded".into());
    }
    let pointer = Arc::as_ptr(graph) as usize;
    if seen[..*count].contains(&pointer) {
        return Ok(());
    }
    if *count == 64 {
        return Err("prepared graph count budget exceeded".into());
    }
    seen[*count] = pointer;
    *count += 1;
    *nodes = nodes
        .checked_add(graph.nodes.len())
        .filter(|n| *n <= 4096)
        .ok_or("prepared graph node budget exceeded")?;
    budget.rows::<(usize, Arc<GraphLayout>)>(1, 0)?;
    for (id, node) in &graph.nodes {
        *pins = pins
            .checked_add(node.input_types.len() + node.output_types.len())
            .filter(|n| *n <= 16384)
            .ok_or("prepared pin budget exceeded")?;
        budget.flow_node(node)?;
        budget.rows::<(NodeId, NodeLayout)>(1, id.len())?;
        budget.rows::<String>(
            node.input_types.len().max(1),
            node.input_types.keys().map(String::len).sum(),
        )?;
        match &node.kind {
            NodeKind::HostQuery { operation, .. }
            | NodeKind::HostCommand { operation, .. }
            | NodeKind::HostTask { operation, .. } => budget.rows::<usize>(
                program
                    .required_specs
                    .iter()
                    .filter(|s| s.operation == *operation)
                    .count(),
                0,
            )?,
            NodeKind::PublicCall { inputs, .. } => budget
                .rows::<(String, PortId)>(inputs.len(), inputs.keys().map(String::len).sum())?,
            NodeKind::Timeline(def) => {
                budget.rows::<blueprint_definition::TimelineTrack>(
                    def.tracks.len(),
                    def.tracks.iter().map(|t| t.id.len() + t.name.len()).sum(),
                )?;
                let total_keys: usize = def
                    .tracks
                    .iter()
                    .map(|t| match &t.kind {
                        blueprint_definition::TimelineTrackKind::Float { keys } => keys.len(),
                        blueprint_definition::TimelineTrackKind::Vector { x, y, z } => {
                            x.len() + y.len() + z.len()
                        }
                        blueprint_definition::TimelineTrackKind::Color { r, g, b, a } => {
                            r.len() + g.len() + b.len() + a.len()
                        }
                        blueprint_definition::TimelineTrackKind::Event { keys } => keys.len(),
                    })
                    .sum();
                budget.rows::<blueprint_definition::TimelineFloatKey>(total_keys, 0)?;
            }
            NodeKind::MathExpression(expr) => {
                budget.rows::<blueprint_definition::MathExprInput>(
                    expr.inputs().len(),
                    expr.source().len(),
                )?;
                budget.rows::<u64>(expr.node_count(), 0)?;
            }
            NodeKind::SubGraph { graph, .. } => {
                budget.rows::<Arc<Graph>>(1, 0)?;
                graph_cost(program, graph, budget, seen, count, nodes, pins, depth + 1)?
            }
            _ => {}
        }
    }
    Ok(())
}
