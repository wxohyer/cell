//! A typed, opaque DTO is parsed once, measured, then consumed. No runtime
//! nodes or signatures are constructed by this pre-materialization phase.
use super::*;

#[derive(Clone, Copy, Debug)]
pub struct ProgramDecodeCost {
    pub nodes: usize,
    pub library_nodes: usize,
    pub derived_credits: u64,
}
pub struct ProgramDecodeCandidate {
    pub(crate) data: ProgramEnvelope,
    pub(crate) limits: ProgramCodecLimits,
    pub(crate) cost: ProgramDecodeCost,
}
impl ProgramDecodeCandidate {
    pub fn cost(&self) -> ProgramDecodeCost {
        self.cost
    }
    /// The caller reserves this amount in its whole-package ledger first.
    /// A failed admission cannot enter Node::new or prepare runtime indexes.
    pub fn into_prepared_program(
        self,
        derived_limit: u64,
    ) -> Result<Arc<bp::PreparedProgram>, String> {
        if self.cost.derived_credits > derived_limit {
            return Err("program derived allocation budget exceeded before materialization".into());
        }
        let mut c = decode_context(self.limits);
        c.catalog = self
            .data
            .libraries
            .into_iter()
            .map(|e| LibraryCatalogEntry {
                library: Arc::new(e.library),
                reference: e.reference,
                package_source: e.package_source,
            })
            .collect();
        validate_catalog(&c.catalog)?;
        let program = Arc::new(bp::CompiledProgram::decode(self.data.program, &mut c)?);
        if program.definition_source.is_none() {
            return Err("release program requires an exact saved definition source".into());
        }
        bp::PreparedProgram::prepare(program)
    }
    pub fn into_program(self, derived_limit: u64) -> Result<Arc<bp::CompiledProgram>, String> {
        Ok(self.into_prepared_program(derived_limit)?.program().clone())
    }
}
pub(crate) fn measure(
    data: &ProgramEnvelope,
    encoded_length: usize,
) -> Result<ProgramDecodeCost, String> {
    #[derive(Default)]
    struct Counts {
        graphs: usize,
        nodes: usize,
        known_pins: usize,
        library_nodes: usize,
    }
    fn flow_outputs(count: usize) -> Result<usize, String> {
        if count > def::MAX_FLOW_OUTPUTS {
            return Err("flow output count exceeds program budget".into());
        }
        Ok(count)
    }
    fn graph(data: &special::GraphData, depth: usize, c: &mut Counts) -> Result<(), String> {
        let limits = def::DefinitionLimits::default();
        if depth > 16 {
            return Err("subgraph depth exceeded before materialization".into());
        }
        c.graphs = c
            .graphs
            .checked_add(1)
            .ok_or("program graph count overflow")?;
        c.nodes = c
            .nodes
            .checked_add(data.nodes.len())
            .ok_or("program node count overflow")?;
        if c.graphs > limits.graphs || c.nodes > limits.nodes {
            return Err("program node/graph budget exceeded before materialization".into());
        }
        for (_, node) in &data.nodes {
            let pins = match &node.kind {
                NodeKindData::SwitchOnInt { cases, .. } => flow_outputs(cases.len())?,
                NodeKindData::SwitchOnString { cases, .. } => flow_outputs(cases.len())?,
                NodeKindData::MultiGate { outputs } | NodeKindData::Sequence { outputs } => {
                    flow_outputs(outputs.len())?
                }
                NodeKindData::FormatText { arguments } => {
                    if *arguments > 256 {
                        return Err("node arity exceeds program budget".into());
                    }
                    arguments + 2
                }
                NodeKindData::ArrayMake { count, .. } => {
                    if *count > 256 {
                        return Err("node arity exceeds program budget".into());
                    }
                    *count as usize + 1
                }
                NodeKindData::LibraryFunction { .. } | NodeKindData::LibraryTask { .. } => {
                    c.library_nodes = c
                        .library_nodes
                        .checked_add(1)
                        .ok_or("program library node overflow")?;
                    0
                }
                NodeKindData::SubGraph { graph: child, .. } => {
                    graph(child, depth + 1, c)?;
                    0
                }
                NodeKindData::GetLocal { .. }
                | NodeKindData::SetLocal { .. }
                | NodeKindData::ArrayGet { .. }
                | NodeKindData::ArraySet { .. }
                | NodeKindData::StructMake { .. }
                | NodeKindData::StructGet { .. }
                | NodeKindData::StructSet { .. }
                | NodeKindData::EnumConst { .. }
                | NodeKindData::EnumIs { .. }
                | NodeKindData::ForEach { .. }
                | NodeKindData::BeginPlay
                | NodeKindData::Branch
                | NodeKindData::DoN
                | NodeKindData::DoOnce
                | NodeKindData::FlipFlop
                | NodeKindData::ForLoop
                | NodeKindData::ForLoopWithBreak
                | NodeKindData::Gate
                | NodeKindData::WhileLoop
                | NodeKindData::Delay
                | NodeKindData::Input { .. }
                | NodeKindData::Const { .. }
                | NodeKindData::Add
                | NodeKindData::Mul
                | NodeKindData::Subtract
                | NodeKindData::Divide
                | NodeKindData::Equal
                | NodeKindData::Compare { .. }
                | NodeKindData::Less
                | NodeKindData::Not
                | NodeKindData::And
                | NodeKindData::Or
                | NodeKindData::NearlyEqual
                | NodeKindData::Clamp
                | NodeKindData::Select
                | NodeKindData::SelectInt
                | NodeKindData::Cast { .. }
                | NodeKindData::GetVariable { .. }
                | NodeKindData::SetVariable { .. }
                | NodeKindData::SelfValue
                | NodeKindData::OwnerValue
                | NodeKindData::GetBinding { .. }
                | NodeKindData::HostQuery { .. }
                | NodeKindData::HostCommand { .. }
                | NodeKindData::HostTask { .. }
                | NodeKindData::EmitEvent { .. }
                | NodeKindData::WaitEvent { .. }
                | NodeKindData::Yield
                | NodeKindData::CallFunction { .. }
                | NodeKindData::CallTask { .. }
                | NodeKindData::PublicCall { .. }
                | NodeKindData::GetPublicProperty { .. }
                | NodeKindData::SubscribePublicSignal { .. }
                | NodeKindData::Return { .. }
                | NodeKindData::Conditional
                | NodeKindData::Loop
                | NodeKindData::Event { .. }
                | NodeKindData::AsyncWait { .. }
                | NodeKindData::ConsoleLog { .. }
                | NodeKindData::PrintString
                | NodeKindData::MathExpression { .. }
                | NodeKindData::Append
                | NodeKindData::Output { .. } => 0,
                NodeKindData::Timeline { curve } => {
                    // 保守估算动态轨道引脚数（固定 10 个 + 最多 MAX_TIMELINE_TRACKS 个）。
                    let tracks = curve.split('|').count().saturating_sub(1);
                    if tracks > def::MAX_TIMELINE_TRACKS {
                        return Err("timeline track count exceeds program budget".into());
                    }
                    10 + tracks
                }
            };
            c.known_pins = c
                .known_pins
                .checked_add(pins)
                .ok_or("program pin count overflow")?;
            if c.known_pins > limits.ports {
                return Err("program generated pin budget exceeded before materialization".into());
            }
        }
        Ok(())
    }
    let mut counts = Counts::default();
    for (_, g) in &data.program.graphs {
        graph(g, 1, &mut counts)?;
    }
    // Serialized map/type/name copies remain covered by the loader's encoded
    // DTO credits. Charge the implicit expansion separately: fixed signatures,
    // explicit Format/Array arity and library-generated UUID/error ports. This
    // is a conservative capacity bound, not a second node-signature algorithm.
    let pins = counts
        .nodes
        .checked_mul(8)
        .and_then(|n| n.checked_add(counts.known_pins))
        .and_then(|n| {
            counts
                .library_nodes
                .checked_mul(1024)
                .and_then(|v| n.checked_add(v))
        })
        .ok_or("program derived pin credit overflow")?
        .min(def::DefinitionLimits::default().ports);
    let row = std::mem::size_of::<(String, bp::ValueType)>()
        .checked_add(64)
        .and_then(|n| n.checked_mul(4))
        .and_then(|n| n.checked_add(128))
        .ok_or("program derived row credit overflow")?;
    let rows = pins
        .checked_mul(row)
        .ok_or("program derived allocation overflow")?;
    let nodes = counts
        .nodes
        .checked_mul(std::mem::size_of::<bp::Node>() + 128)
        .ok_or("program node allocation overflow")?;
    // Shared calls reuse Arc metadata. This additional text allowance also
    // covers repeated contract-derived strings without guessing their length.
    let library_text = encoded_length
        .checked_mul(2)
        .and_then(|n| n.checked_mul(counts.library_nodes))
        .ok_or("program library text allocation overflow")?;
    let credits = rows
        .checked_add(nodes)
        .and_then(|n| n.checked_add(library_text))
        .ok_or("program derived allocation overflow")?;
    Ok(ProgramDecodeCost {
        nodes: counts.nodes,
        library_nodes: counts.library_nodes,
        derived_credits: u64::try_from(credits)
            .map_err(|_| "program allocation credit conversion")?,
    })
}
