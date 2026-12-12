//! Nonblocking debug protocol. Scheduling and installation permits remain owned by Runtime.
use crate::*;

/// Recognize only the VM's execution limits, not arbitrary host budget errors.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecutionLimitFault {
    Depth,
    Steps,
}

impl ExecutionLimitFault {
    pub fn from_message(message: &str) -> Option<Self> {
        match message {
            "execution call depth exhausted" => Some(Self::Depth),
            "execution step budget exhausted" => Some(Self::Steps),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum DebugSourceKind {
    Authored,
    GeneratedDefault,
    ImportedProjection,
    ParameterBinding,
}
pub type DebuggerSourceKind = DebugSourceKind;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum DebugPhase {
    BeforeNode,
    BeforeEffect,
    AfterEffect,
    CallEnter,
    CallReturn,
    AwaitInstall,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugCursor {
    pub scope: InvocationScope,
    pub frame: FrameId,
    pub source: SourceLocation,
    pub runtime_node: NodeId,
    pub ordinal: u64,
    pub phase: DebugPhase,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugPauseReason {
    Requested,
    Breakpoint,
    Step,
    HostBoundary,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugPause {
    pub generation: u64,
    pub reason: DebugPauseReason,
    pub cursor: DebugCursor,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugCommand {
    PauseNext,
    Continue,
    StepInto,
    StepOver,
    StepOut,
    Cancel,
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum DebugGranularity {
    /// Preserve the low-level protocol used by effect/install diagnostics.
    #[default]
    Checkpoint,
    /// Stop at visible author nodes rather than every internal effect phase.
    Node,
}
#[derive(Clone, Debug, Default)]
pub struct DebugPolicy {
    pub breakpoints: Vec<SourceLocation>,
    pub stop_on_entry: bool,
    pub granularity: DebugGranularity,
    pub source: Option<DefinitionSourceKey>,
}

/// One executable author location in an immutable compiled program.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugSite {
    pub source: SourceLocation,
    pub runtime_node: NodeId,
    pub definition_source: Option<DefinitionSourceKey>,
}

impl CompiledProgram {
    pub fn debug_sites(&self) -> Vec<DebugSite> {
        let mut sites = self
            .sources
            .nodes
            .iter()
            .filter_map(|((graph, node), source)| {
                let kind = self.sources.debug_sources.get(&(*graph, node.clone()));
                (source.owner == self.owner
                    && source.graph == *graph
                    && source.node.is_some()
                    && source.pin.is_none()
                    && source.port.is_none()
                    && kind.is_none_or(|kind| *kind == DebugSourceKind::Authored)
                    && self
                        .graphs
                        .get(graph)
                        .is_some_and(|g| g.nodes.contains_key(node)))
                .then(|| DebugSite {
                    source: source.clone(),
                    runtime_node: node.clone(),
                    definition_source: self.definition_source,
                })
            })
            .collect::<Vec<_>>();
        sites.sort_by(|a, b| {
            (a.source.graph, &a.runtime_node).cmp(&(b.source.graph, &b.runtime_node))
        });
        sites
    }

    pub(crate) fn bind_debug_policy(
        &self,
        policy: &DebugPolicy,
    ) -> Result<std::collections::HashSet<SourceLocation>, String> {
        if policy.breakpoints.len() > 4096 {
            return Err("debug breakpoint budget exceeded".into());
        }
        if policy.source.is_some() && policy.source != self.definition_source {
            return Err("debug policy has a different frozen code version".into());
        }
        if policy.breakpoints.is_empty() {
            return Ok(Default::default());
        }
        let sites = self
            .debug_sites()
            .into_iter()
            .map(|site| site.source)
            .collect::<std::collections::HashSet<_>>();
        let mut bound = std::collections::HashSet::new();
        for source in &policy.breakpoints {
            if !sites.contains(source) {
                return Err("breakpoint is not an executable author node in this program".into());
            }
            if !bound.insert(source.clone()) {
                return Err("duplicate debug breakpoint".into());
            }
        }
        Ok(bound)
    }

    pub fn validate_debug_policy(&self, policy: &DebugPolicy) -> Result<(), String> {
        self.bind_debug_policy(policy).map(|_| ())
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DebugSnapshotLimits {
    pub frames: usize,
    pub values: usize,
    pub bytes: usize,
}

/// Optional diagnostic storage. Enabling this never enables pause or evaluation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DebugCapturePolicy {
    pub trace_events: usize,
    pub trace_bytes: usize,
    pub fault_limits: DebugSnapshotLimits,
    pub capture_faults: bool,
}
impl Default for DebugCapturePolicy {
    fn default() -> Self {
        Self {
            trace_events: 0,
            trace_bytes: 0,
            fault_limits: DebugSnapshotLimits {
                frames: 0,
                values: 0,
                bytes: 0,
            },
            capture_faults: false,
        }
    }
}
impl DebugCapturePolicy {
    pub fn editor() -> Self {
        Self {
            trace_events: 128,
            trace_bytes: 32 * 1024,
            fault_limits: DebugSnapshotLimits::default(),
            capture_faults: true,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugPinSite {
    pub source: SourceLocation,
    pub runtime_node: NodeId,
    pub pin: String,
    pub input: bool,
    pub ty: ValueType,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DebugPinState {
    Cached,
    NotEvaluated,
    Unavailable,
    Truncated,
}
#[derive(Clone, Debug, PartialEq)]
pub struct DebugPinSnapshot {
    pub source: SourceLocation,
    pub frame: FrameId,
    pub ty: ValueType,
    pub value: Option<Value>,
    pub state: DebugPinState,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugTraceRecord {
    pub sequence: u64,
    pub steps_used: u64,
    pub cursor: DebugCursor,
}
#[derive(Clone, Debug)]
pub struct DebugTraceSnapshot {
    pub scope: InvocationScope,
    pub definition_source: Option<DefinitionSourceKey>,
    pub events: Vec<DebugTraceRecord>,
    pub total: u64,
    pub dropped: u64,
    pub truncated: bool,
    pub enabled: bool,
}
#[derive(Clone, Debug)]
pub struct DebugFaultSnapshot {
    pub scope: InvocationScope,
    pub definition_source: Option<DefinitionSourceKey>,
    pub source: Option<SourceLocation>,
    pub frames: Vec<DebugFrameSnapshot>,
    pub pins: Vec<DebugPinSnapshot>,
    pub message: String,
    pub steps_used: u64,
    pub charged_bytes: usize,
    pub truncated: bool,
}

impl CompiledProgram {
    /// Only real mapped data pins; synthesized defaults and flow pins are excluded.
    pub fn debug_pin_sites(&self) -> Vec<DebugPinSite> {
        let mut sites = self
            .sources
            .pins
            .iter()
            .filter_map(|(key, source)| {
                self.debug_pin_mapping(key, source)
                    .map(|(input, ty)| DebugPinSite {
                        source: source.clone(),
                        runtime_node: key.1.clone(),
                        pin: key.2.clone(),
                        input,
                        ty,
                    })
            })
            .collect::<Vec<_>>();
        sites.sort_by(|a, b| {
            (
                a.source.graph,
                a.source.node,
                a.source.pin,
                a.source.port,
                &a.runtime_node,
                &a.pin,
                a.input,
            )
                .cmp(&(
                    b.source.graph,
                    b.source.node,
                    b.source.pin,
                    b.source.port,
                    &b.runtime_node,
                    &b.pin,
                    b.input,
                ))
        });
        sites.dedup_by(|a, b| a.source == b.source);
        sites
    }

    pub(crate) fn debug_pin_mapping(
        &self,
        key: &(blueprint_definition::GraphId, NodeId, String),
        source: &SourceLocation,
    ) -> Option<(bool, ValueType)> {
        if source.owner != self.owner
            || source.graph != key.0
            || source.node.is_none()
            || source.pin.is_none()
            || key.1.len() > 1024
            || key.2.len() > 1024
        {
            return None;
        }
        let node = self.graphs.get(&key.0)?.nodes.get(&key.1)?;
        let node_source = self.sources.nodes.get(&(key.0, key.1.clone()))?;
        if node_source.owner != source.owner
            || node_source.graph != source.graph
            || node_source.node != source.node
        {
            return None;
        }
        match self
            .sources
            .debug_sources
            .get(&(key.0, key.1.clone()))
            .copied()
            .unwrap_or(DebugSourceKind::Authored)
        {
            DebugSourceKind::GeneratedDefault | DebugSourceKind::ImportedProjection => return None,
            DebugSourceKind::ParameterBinding => {
                let NodeKind::Input { name, ty } = &node.kind else {
                    return None;
                };
                if key.2 != "out"
                    || node_source != source
                    || !self.entries.values().any(|entry| {
                        entry.graph == key.0
                            && entry.inputs.iter().any(|port| {
                                source.port == Some(port.id)
                                    && *name == port.id.to_string()
                                    && *ty == port.ty
                            })
                    })
                {
                    return None;
                }
            }
            DebugSourceKind::Authored => {}
        }
        if let Some(ty) = node.input_types.get(&key.2) {
            Some((true, ty.clone()))
        } else {
            node.output_types.get(&key.2).map(|ty| (false, ty.clone()))
        }
    }
}
impl Default for DebugSnapshotLimits {
    fn default() -> Self {
        Self {
            frames: 64,
            values: 256,
            bytes: 64 * 1024,
        }
    }
}
#[derive(Clone, Debug)]
pub struct DebugValueSnapshot {
    pub name: String,
    pub port: Option<blueprint_definition::PortId>,
    pub ty: ValueType,
    pub value: Option<Value>,
    pub truncated: bool,
}
#[derive(Clone, Debug)]
pub struct DebugLocalSnapshot {
    pub id: blueprint_definition::LocalVariableId,
    pub name: String,
    pub ty: ValueType,
    pub value: Option<Value>,
    pub truncated: bool,
}
#[derive(Clone, Debug)]
pub struct DebugFrameSnapshot {
    pub frame: FrameId,
    pub graph: blueprint_definition::GraphId,
    pub entry: Option<EntryKey>,
    pub source: Option<SourceLocation>,
    pub arguments: Vec<DebugValueSnapshot>,
    pub locals: Vec<DebugLocalSnapshot>,
    pub local_epoch: u64,
    pub outputs: Vec<DebugValueSnapshot>,
    pub temporaries: Vec<DebugValueSnapshot>,
    pub truncated: bool,
}
#[derive(Clone, Debug)]
pub struct InvocationDebugSnapshot {
    pub scope: InvocationScope,
    pub pause: DebugPause,
    pub definition_source: Option<DefinitionSourceKey>,
    pub frames: Vec<DebugFrameSnapshot>,
    pub steps_used: u64,
    pub charged_bytes: usize,
    pub truncated: bool,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DebugInstallIdentity {
    pub scope: InvocationScope,
    pub call: EffectCallId,
    pub ticket: Option<HostTaskHandle>,
}
#[derive(Clone, Debug)]
pub(crate) struct InvocationDebug {
    pub policy: DebugPolicy,
    pub generation: u64,
    pub request: Option<DebugCommand>,
    /// Captured for the accepted request; breakpoint policy replacement cannot
    /// change a step already in flight. Each new request selects its own mode.
    pub request_granularity: Option<DebugGranularity>,
    pub origin: Option<(FrameId, usize)>,
    pub origin_cursor: Option<DebugCursor>,
    pub bound: std::collections::HashSet<SourceLocation>,
    pub policy_charge: usize,
    pub breakpoint_visits: std::collections::HashMap<
        (
            FrameId,
            blueprint_definition::GraphId,
            blueprint_definition::NodeId,
        ),
        u64,
    >,
    pub skip: Option<DebugCursor>,
    pub progress: bool,
    pub candidate: Option<DebugCursor>,
    pub pause: Option<DebugPause>,
    pub install: Option<DebugInstallIdentity>,
}
