//! Private debugger requests reuse the live Runtime scheduler and its exact leases.
use super::{BridgeError, RuntimeInstanceRef};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebugTaskRef {
    pub instance: RuntimeInstanceRef,
    pub task: blueprint::TaskId,
    pub generation: u64,
}
impl From<blueprint::TaskHandle> for DebugTaskRef {
    fn from(value: blueprint::TaskHandle) -> Self {
        Self {
            instance: value.instance.into(),
            task: value.task,
            generation: value.generation,
        }
    }
}
impl From<DebugTaskRef> for blueprint::TaskHandle {
    fn from(value: DebugTaskRef) -> Self {
        Self {
            instance: value.instance.into(),
            task: value.task,
            generation: value.generation,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebugLease {
    pub task: DebugTaskRef,
    pub invocation: blueprint::InvocationId,
    pub pause_generation: u64,
    pub query_epoch: u64,
    pub host_generation: u64,
    #[serde(deserialize_with = "required_optional_generation")]
    pub core_pause_generation: Option<u64>,
}
fn required_optional_generation<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<u64>, D::Error> {
    Option::<u64>::deserialize(d)
}
impl From<cell_runtime::DebugTaskLease> for DebugLease {
    fn from(value: cell_runtime::DebugTaskLease) -> Self {
        Self {
            task: value.task.into(),
            invocation: value.scope.invocation,
            pause_generation: value.pause_generation,
            query_epoch: value.query_epoch,
            host_generation: value.host_generation,
            core_pause_generation: value.core_pause_generation,
        }
    }
}
impl From<DebugLease> for cell_runtime::DebugTaskLease {
    fn from(value: DebugLease) -> Self {
        let task: blueprint::TaskHandle = value.task.into();
        Self {
            scope: blueprint::InvocationScope {
                run: task.instance.owner.run,
                owner: task.instance.owner,
                instance: task.instance,
                invocation: value.invocation,
                task: task.task,
            },
            task,
            pause_generation: value.pause_generation,
            query_epoch: value.query_epoch,
            host_generation: value.host_generation,
            core_pause_generation: value.core_pause_generation,
        }
    }
}
/// A frame is meaningful only within this exact paused task lease.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebugFrameRef {
    pub task: DebugLease,
    pub frame: blueprint::FrameId,
}
impl From<DebugFrameRef> for cell_runtime::DebugFrameLease {
    fn from(value: DebugFrameRef) -> Self {
        Self {
            task: value.task.into(),
            frame: value.frame,
        }
    }
}
/// Keep the complete scope on the wire, including both owner and instance identities.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebugScope {
    pub run: blueprint::RunId,
    pub owner: super::RuntimeOwnerRef,
    pub instance: RuntimeInstanceRef,
    pub invocation: blueprint::InvocationId,
    pub task: blueprint::TaskId,
}
impl From<blueprint::InvocationScope> for DebugScope {
    fn from(value: blueprint::InvocationScope) -> Self {
        Self {
            run: value.run,
            owner: value.owner.into(),
            instance: value.instance.into(),
            invocation: value.invocation,
            task: value.task,
        }
    }
}
impl From<DebugScope> for blueprint::InvocationScope {
    fn from(value: DebugScope) -> Self {
        Self {
            run: value.run,
            owner: value.owner.into(),
            instance: value.instance.into(),
            invocation: value.invocation,
            task: value.task,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebugHistoryRef {
    pub scope: DebugScope,
    pub generation: u64,
}
impl From<cell_runtime::DebugHistoryLease> for DebugHistoryRef {
    fn from(value: cell_runtime::DebugHistoryLease) -> Self {
        Self {
            scope: value.scope.into(),
            generation: value.generation,
        }
    }
}
impl From<DebugHistoryRef> for cell_runtime::DebugHistoryLease {
    fn from(value: DebugHistoryRef) -> Self {
        Self {
            scope: value.scope.into(),
            generation: value.generation,
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebugLimits {
    pub frames: usize,
    pub values: usize,
    pub bytes: usize,
}
impl From<DebugLimits> for blueprint::DebugSnapshotLimits {
    fn from(value: DebugLimits) -> Self {
        Self {
            frames: value.frames,
            values: value.values,
            bytes: value.bytes,
        }
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebugHistoryBudget {
    pub records: usize,
    pub bytes: usize,
}
impl Default for DebugHistoryBudget {
    fn default() -> Self {
        Self {
            records: 32,
            bytes: 2 * 1024 * 1024,
        }
    }
}
impl From<DebugHistoryBudget> for cell_runtime::DebugHistoryLimits {
    fn from(value: DebugHistoryBudget) -> Self {
        Self {
            records: value.records,
            bytes: value.bytes,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DebugSource {
    pub project: db::ProjectId,
    pub asset: db::AssetId,
    pub definition: blueprint_editor::DefinitionId,
    pub graph: blueprint_editor::GraphId,
    #[serde(deserialize_with = "required_optional_node")]
    pub node: Option<blueprint_editor::BlueprintNodeId>,
    #[serde(deserialize_with = "required_optional_pin")]
    pub pin: Option<blueprint_editor::BlueprintPinId>,
    #[serde(deserialize_with = "required_optional_port")]
    pub port: Option<blueprint_editor::PortId>,
}
fn required_optional_node<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<blueprint_editor::BlueprintNodeId>, D::Error> {
    Option::deserialize(d)
}
fn required_optional_pin<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<blueprint_editor::BlueprintPinId>, D::Error> {
    Option::deserialize(d)
}
fn required_optional_port<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<blueprint_editor::PortId>, D::Error> {
    Option::deserialize(d)
}
impl From<blueprint::SourceLocation> for DebugSource {
    fn from(value: blueprint::SourceLocation) -> Self {
        Self {
            project: db::ProjectId::from_raw(value.owner.project),
            asset: db::AssetId::from_raw(value.owner.resource),
            definition: value.owner.definition,
            graph: value.graph,
            node: value.node,
            pin: value.pin,
            port: value.port,
        }
    }
}
impl From<DebugSource> for blueprint::SourceLocation {
    fn from(value: DebugSource) -> Self {
        Self {
            owner: blueprint::SourceOwner {
                project: value.project.into_raw(),
                resource: value.asset.into_raw(),
                definition: value.definition,
            },
            graph: value.graph,
            node: value.node,
            pin: value.pin,
            port: value.port,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum DebugIntent {
    #[serde(skip)]
    AuthorizeReadback {
        run: blueprint::RunId,
        host_generation: Option<u64>,
    },
    Targets {
        run: blueprint::RunId,
        limit: usize,
    },
    Pause {
        task: DebugTaskRef,
    },
    Continue {
        lease: DebugLease,
    },
    StepInto {
        lease: DebugLease,
    },
    StepOver {
        lease: DebugLease,
    },
    StepOut {
        lease: DebugLease,
    },
    Cancel {
        lease: DebugLease,
    },
    Frames {
        lease: DebugLease,
        frames: usize,
        values: usize,
        bytes: usize,
    },
    Variables {
        lease: DebugLease,
        offset: usize,
        limit: usize,
        bytes: usize,
    },
    Breakpoints {
        instance: RuntimeInstanceRef,
        sources: Vec<DebugSource>,
        stop_on_entry: bool,
    },
    Pins {
        instance: RuntimeInstanceRef,
        limit: usize,
        bytes: usize,
    },
    Watch {
        lease: DebugFrameRef,
        pin_source: DebugSource,
        limits: DebugLimits,
    },
    Trace {
        lease: DebugLease,
        limit: usize,
        bytes: usize,
    },
    Capture {
        run: blueprint::RunId,
        trace_events: usize,
        trace_bytes: usize,
        fault_limits: DebugLimits,
        capture_faults: bool,
        #[serde(default)]
        history_limits: DebugHistoryBudget,
    },
    History {
        run: blueprint::RunId,
        limit: usize,
    },
    HistoryFault {
        lease: DebugHistoryRef,
        limits: DebugLimits,
    },
    HistoryTrace {
        lease: DebugHistoryRef,
        limit: usize,
        bytes: usize,
    },
    HistoryVariables {
        lease: DebugHistoryRef,
        offset: usize,
        limit: usize,
        bytes: usize,
    },
}
impl DebugIntent {
    pub fn operation(&self) -> &'static str {
        match self {
            Self::AuthorizeReadback { .. } => "run.debug.readback",
            Self::Targets { .. } => "run.debug.targets",
            Self::Pause { .. } => "run.debug.pause",
            Self::Continue { .. } => "run.debug.continue",
            Self::StepInto { .. } => "run.debug.step_into",
            Self::StepOver { .. } => "run.debug.step_over",
            Self::StepOut { .. } => "run.debug.step_out",
            Self::Cancel { .. } => "run.debug.cancel",
            Self::Frames { .. } => "run.debug.frames",
            Self::Variables { .. } => "run.debug.variables",
            Self::Breakpoints { .. } => "run.debug.breakpoints",
            Self::Pins { .. } => "run.debug.pins",
            Self::Watch { .. } => "run.debug.watch",
            Self::Trace { .. } => "run.debug.trace",
            Self::Capture { .. } => "run.debug.capture",
            Self::History { .. } => "run.debug.history",
            Self::HistoryFault { .. } => "run.debug.history_fault",
            Self::HistoryTrace { .. } => "run.debug.history_trace",
            Self::HistoryVariables { .. } => "run.debug.history_variables",
        }
    }
    pub fn run(&self) -> blueprint::RunId {
        match self {
            Self::AuthorizeReadback { run, .. }
            | Self::Targets { run, .. }
            | Self::Capture { run, .. }
            | Self::History { run, .. } => *run,
            Self::Pause { task } => task.instance.owner.run,
            Self::Continue { lease }
            | Self::StepInto { lease }
            | Self::StepOver { lease }
            | Self::StepOut { lease }
            | Self::Cancel { lease }
            | Self::Frames { lease, .. }
            | Self::Variables { lease, .. }
            | Self::Trace { lease, .. } => lease.task.instance.owner.run,
            Self::Watch { lease, .. } => lease.task.task.instance.owner.run,
            Self::Breakpoints { instance, .. } | Self::Pins { instance, .. } => instance.owner.run,
            Self::HistoryFault { lease, .. }
            | Self::HistoryTrace { lease, .. }
            | Self::HistoryVariables { lease, .. } => lease.scope.run,
        }
    }
    pub fn lease(&self) -> Option<&DebugLease> {
        match self {
            Self::Continue { lease }
            | Self::StepInto { lease }
            | Self::StepOver { lease }
            | Self::StepOut { lease }
            | Self::Cancel { lease }
            | Self::Frames { lease, .. }
            | Self::Variables { lease, .. }
            | Self::Trace { lease, .. } => Some(lease),
            Self::Watch { lease, .. } => Some(&lease.task),
            _ => None,
        }
    }
    /// The final encoded result, including proof metadata, must fit this budget.
    pub fn output_bytes(&self) -> usize {
        match self {
            Self::Pins { bytes, .. }
            | Self::Trace { bytes, .. }
            | Self::HistoryTrace { bytes, .. }
            | Self::HistoryVariables { bytes, .. } => *bytes,
            Self::Watch { limits, .. } | Self::HistoryFault { limits, .. } => limits.bytes,
            Self::History { .. } | Self::Capture { .. } => 64 * 1024,
            _ => super::protocol::MAX_RESULT_BYTES,
        }
    }
    pub fn validate(&self) -> Result<(), BridgeError> {
        let invalid = || {
            BridgeError::new(
                "invalid_request",
                "debug request exceeds exact identity or bounded query contract",
            )
        };
        let task = match self {
            Self::Pause { task } => Some(task),
            _ => self.lease().map(|l| &l.task),
        };
        if task.is_some_and(|t| {
            t.generation == 0 || t.instance.generation == 0 || t.instance.owner.generation == 0
        }) {
            return Err(invalid());
        }
        if self
            .lease()
            .is_some_and(|l| l.pause_generation == 0 || l.core_pause_generation == Some(0))
        {
            return Err(invalid());
        }
        let limits_valid = |limits: &DebugLimits| {
            (1..=64).contains(&limits.frames)
                && (1..=4096).contains(&limits.values)
                && (1..=1024 * 1024).contains(&limits.bytes)
        };
        let history = match self {
            Self::HistoryFault { lease, .. }
            | Self::HistoryTrace { lease, .. }
            | Self::HistoryVariables { lease, .. } => Some(lease),
            _ => None,
        };
        if history.is_some_and(|lease| {
            lease.generation == 0
                || lease.scope.owner.generation == 0
                || lease.scope.instance.generation == 0
                || lease.scope.run != lease.scope.owner.run
                || lease.scope.owner != lease.scope.instance.owner
        }) {
            return Err(invalid());
        }
        match self {
            Self::Pins {
                instance,
                limit,
                bytes,
            } if instance.generation == 0
                || instance.owner.generation == 0
                || !(1..=4096).contains(limit)
                || !(1..=1024 * 1024).contains(bytes) =>
            {
                return Err(invalid());
            }
            Self::Watch {
                pin_source, limits, ..
            } if pin_source.node.is_none() || pin_source.pin.is_none() || !limits_valid(limits) => {
                return Err(invalid());
            }
            Self::HistoryFault { limits, .. } if !limits_valid(limits) => return Err(invalid()),
            Self::Trace { limit, bytes, .. } | Self::HistoryTrace { limit, bytes, .. }
                if !(1..=4096).contains(limit) || !(1..=1024 * 1024).contains(bytes) =>
            {
                return Err(invalid());
            }
            Self::History { limit, .. } if !(1..=32).contains(limit) => return Err(invalid()),
            Self::HistoryVariables {
                offset,
                limit,
                bytes,
                ..
            } if !(1..=256).contains(limit)
                || !(1..=1024 * 1024).contains(bytes)
                || offset.checked_add(*limit).is_none() =>
            {
                return Err(invalid());
            }
            Self::Capture {
                trace_events,
                trace_bytes,
                fault_limits,
                capture_faults,
                history_limits,
                ..
            } if *trace_events > 4096
                || *trace_bytes > 1024 * 1024
                || (*trace_events == 0) != (*trace_bytes == 0)
                || fault_limits.frames > 64
                || fault_limits.values > 4096
                || fault_limits.bytes > 1024 * 1024
                || (*capture_faults && !limits_valid(fault_limits))
                || history_limits.records > 32
                || history_limits.bytes > 2 * 1024 * 1024
                || (history_limits.records == 0) != (history_limits.bytes == 0) =>
            {
                return Err(invalid());
            }
            _ => {}
        }
        match self {
            Self::Targets { limit, .. } if *limit == 0 || *limit > 1024 => Err(invalid()),
            Self::Frames {
                frames,
                values,
                bytes,
                ..
            } if *frames == 0
                || *frames > 64
                || *values == 0
                || *values > 4096
                || *bytes == 0
                || *bytes > 1024 * 1024 =>
            {
                Err(invalid())
            }
            Self::Variables { limit, bytes, .. }
                if *limit == 0 || *limit > 256 || *bytes == 0 || *bytes > 1024 * 1024 =>
            {
                Err(invalid())
            }
            Self::Breakpoints {
                instance, sources, ..
            } if instance.generation == 0
                || instance.owner.generation == 0
                || sources.len() > 1024 =>
            {
                Err(invalid())
            }
            _ => Ok(()),
        }
    }
}

/// P4 tools share the existing Runtime request envelope and private receipt path.
pub fn tool_request(name: &str, args: serde_json::Value) -> Result<super::Request, BridgeError> {
    if !super::schema::debug_inspection_inputs()
        .iter()
        .any(|(tool, ..)| *tool == name)
    {
        return super::runtime_protocol::tool_request(name, args);
    }
    let mut object = args
        .as_object()
        .cloned()
        .ok_or_else(|| BridgeError::new("invalid_request", "debug arguments must be an object"))?;
    if object.contains_key("action") {
        return Err(BridgeError::new(
            "invalid_request",
            "debug action is selected by the declared tool",
        ));
    }
    object.insert(
        "action".into(),
        serde_json::json!(name.strip_prefix("run.debug.").unwrap()),
    );
    let control: DebugIntent =
        serde_json::from_value(serde_json::Value::Object(object)).map_err(|_| {
            BridgeError::new(
                "invalid_request",
                "debug arguments must match the strict declared schema",
            )
        })?;
    control.validate()?;
    Ok(super::Request::Runtime {
        intent: super::RuntimeIntent::Debug { control },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    fn lease() -> DebugLease {
        let owner = super::super::RuntimeOwnerRef {
            run: SystemIdGenerator.generate(),
            owner: SystemIdGenerator.generate(),
            generation: 1,
        };
        DebugLease {
            task: DebugTaskRef {
                instance: RuntimeInstanceRef {
                    owner,
                    instance: SystemIdGenerator.generate(),
                    generation: 1,
                },
                task: SystemIdGenerator.generate(),
                generation: 1,
            },
            invocation: SystemIdGenerator.generate(),
            pause_generation: 1,
            query_epoch: 0,
            host_generation: 10,
            core_pause_generation: Some(1),
        }
    }
    #[test]
    fn exact_kernel_lease_roundtrip_and_no_missing_or_raw_identity_defaults() {
        let original = lease();
        let kernel: cell_runtime::DebugTaskLease = original.clone().into();
        assert_eq!(DebugLease::from(kernel.clone()), original);
        assert_eq!(kernel.scope.instance, kernel.task.instance);
        let mut wire = serde_json::to_value(&original).unwrap();
        wire.as_object_mut()
            .unwrap()
            .remove("core_pause_generation");
        assert!(serde_json::from_value::<DebugLease>(wire).is_err());
        let mut wire = serde_json::to_value(&original).unwrap();
        wire["task"]["task"] = serde_json::json!(original.task.task.as_raw().to_string());
        assert!(serde_json::from_value::<DebugLease>(wire).is_err());
        let mut bad = original;
        bad.pause_generation = 0;
        assert!(
            DebugIntent::Frames {
                lease: bad,
                frames: 32,
                values: 128,
                bytes: 32768
            }
            .validate()
            .is_err()
        );
    }
    #[test]
    fn all_declared_private_tools_have_real_runtime_requests_and_require_write() {
        let lease = lease();
        for (name, _, schema, readonly) in super::super::debug_schema::inputs() {
            assert!(
                !readonly,
                "{name} must require independent write grant even for reads"
            );
            assert_eq!(schema["additionalProperties"], false);
            let args = match name {
                "run.debug.targets" => {
                    serde_json::json!({"run":lease.task.instance.owner.run,"limit":1024})
                }
                "run.debug.pause" => serde_json::json!({"task":lease.task}),
                "run.debug.frames" => {
                    serde_json::json!({"lease":lease,"frames":32,"values":128,"bytes":32768})
                }
                "run.debug.variables" => {
                    serde_json::json!({"lease":lease,"offset":0,"limit":128,"bytes":32768})
                }
                "run.debug.breakpoints" => {
                    serde_json::json!({"instance":lease.task.instance,"sources":[],"stop_on_entry":true})
                }
                _ => serde_json::json!({"lease":lease}),
            };
            let request = super::super::runtime_protocol::tool_request(name, args).unwrap();
            let super::super::Request::Runtime { intent } = request else {
                panic!("wrong path")
            };
            assert_eq!(intent.operation(), name);
            assert_eq!(intent.run(), Some(lease.task.instance.owner.run));
            assert!(!intent.is_read_only());
            assert!(
                super::super::runtime_protocol::tool_request(name, serde_json::json!({})).is_err()
            );
        }
        assert!(
            super::super::runtime_protocol::tool_request(
                "run.debug.host_rpc",
                serde_json::json!({})
            )
            .is_err()
        );
    }
    #[test]
    fn private_authorization_probe_cannot_be_supplied_by_a_wire_client() {
        assert!(serde_json::from_value::<DebugIntent>(serde_json::json!({"action":"authorize_readback","run":lease().task.instance.owner.run,"host_generation":1})).is_err());
    }
}

#[cfg(test)]
mod inspection_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use serde_json::{Value, json};
    fn context() -> (DebugLease, DebugFrameRef, DebugHistoryRef, DebugSource) {
        let owner = super::super::RuntimeOwnerRef {
            run: SystemIdGenerator.generate(),
            owner: SystemIdGenerator.generate(),
            generation: 1,
        };
        let task = DebugTaskRef {
            instance: RuntimeInstanceRef {
                owner,
                instance: SystemIdGenerator.generate(),
                generation: 1,
            },
            task: SystemIdGenerator.generate(),
            generation: 1,
        };
        let lease = DebugLease {
            task,
            invocation: SystemIdGenerator.generate(),
            pause_generation: 1,
            query_epoch: 0,
            host_generation: 3,
            core_pause_generation: Some(1),
        };
        let frame = DebugFrameRef {
            task: lease.clone(),
            frame: SystemIdGenerator.generate(),
        };
        let history = DebugHistoryRef {
            scope: DebugScope {
                run: owner.run,
                owner,
                instance: task.instance,
                invocation: lease.invocation,
                task: task.task,
            },
            generation: 2,
        };
        let source = DebugSource {
            project: SystemIdGenerator.generate(),
            asset: SystemIdGenerator.generate(),
            definition: SystemIdGenerator.generate(),
            graph: SystemIdGenerator.generate(),
            node: Some(SystemIdGenerator.generate()),
            pin: Some(SystemIdGenerator.generate()),
            port: None,
        };
        (lease, frame, history, source)
    }
    fn examples() -> Vec<(&'static str, Value)> {
        let (lease, frame, history, source) = context();
        let limits = json!({"frames":16,"values":64,"bytes":16384});
        vec![
            (
                "run.debug.pins",
                json!({"instance":lease.task.instance,"limit":4096,"bytes":1048576}),
            ),
            (
                "run.debug.watch",
                json!({"lease":frame,"pin_source":source,"limits":limits}),
            ),
            (
                "run.debug.trace",
                json!({"lease":lease,"limit":128,"bytes":32768}),
            ),
            (
                "run.debug.capture",
                json!({"run":lease.task.instance.owner.run,"trace_events":128,"trace_bytes":32768,"fault_limits":limits,"capture_faults":true}),
            ),
            (
                "run.debug.history",
                json!({"run":lease.task.instance.owner.run,"limit":32}),
            ),
            (
                "run.debug.history_fault",
                json!({"lease":history,"limits":limits}),
            ),
            (
                "run.debug.history_trace",
                json!({"lease":history,"limit":128,"bytes":32768}),
            ),
            (
                "run.debug.history_variables",
                json!({"lease":history,"offset":0,"limit":64,"bytes":16384}),
            ),
        ]
    }
    #[test]
    fn all_p4_tools_have_strict_schemas_private_grants_and_all_three_request_layers() {
        for (name, args) in examples() {
            let request = tool_request(name, args.clone()).unwrap();
            let wire = serde_json::to_value(&request).unwrap();
            let request: super::super::Request = serde_json::from_value(wire).unwrap();
            let super::super::Request::Runtime { intent } = request else {
                panic!("wrong request layer")
            };
            assert_eq!(intent.operation(), name);
            assert!(!intent.is_read_only());
            intent.validate().unwrap();
            let control_wire = serde_json::to_value(&intent).unwrap();
            let view = super::super::ViewIntent::Runtime {
                operation: "operation".into(),
                control: Box::new(intent),
            };
            let view_wire = serde_json::to_value(view).unwrap();
            assert_eq!(view_wire["control"], control_wire);
            let _: super::super::ViewIntent = serde_json::from_value(view_wire).unwrap();
            let tools = super::super::mcp::tools();
            let tool = tools
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["name"] == name)
                .unwrap();
            assert_eq!(tool["inputSchema"]["additionalProperties"], false);
            assert_eq!(tool["annotations"]["readOnlyHint"], false);
            assert_eq!(tool["annotations"]["idempotentHint"], false);
            assert!(
                super::super::protocol::capabilities()["features"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(name))
            );
            let schema = super::super::schema::debug_inspection_inputs()
                .into_iter()
                .find(|v| v.0 == name)
                .unwrap()
                .2;
            for field in schema["required"].as_array().unwrap() {
                let mut missing = args.clone();
                missing
                    .as_object_mut()
                    .unwrap()
                    .remove(field.as_str().unwrap());
                assert!(tool_request(name, missing).is_err(), "{name}: {field}");
            }
            let mut extra = args.clone();
            extra["force_evaluate"] = json!(true);
            assert!(tool_request(name, extra).is_err());
            let mut spoof = args;
            spoof["action"] = json!("continue");
            assert!(tool_request(name, spoof).is_err());
        }
    }
    #[test]
    fn p4_limits_do_not_clamp_or_replace_missing_lease_versions() {
        for (name, mut args) in examples() {
            match name {
                "run.debug.pins" | "run.debug.trace" | "run.debug.history_trace" => {
                    args["limit"] = json!(4097);
                }
                "run.debug.history" => {
                    args["limit"] = json!(33);
                }
                "run.debug.history_variables" => {
                    args["limit"] = json!(257);
                }
                "run.debug.watch" | "run.debug.history_fault" => {
                    args["limits"]["bytes"] = json!(1048577);
                }
                "run.debug.capture" => {
                    args["trace_bytes"] = json!(0);
                }
                _ => unreachable!(),
            }
            assert!(tool_request(name, args).is_err());
        }
        let (lease, frame, mut history, source) = context();
        let mut frame_wire = serde_json::to_value(frame).unwrap();
        frame_wire["task"]
            .as_object_mut()
            .unwrap()
            .remove("host_generation");
        assert!(tool_request("run.debug.watch", json!({"lease":frame_wire,"pin_source":source,"limits":{"frames":1,"values":1,"bytes":4096}})).is_err());
        let mut scope = serde_json::to_value(history).unwrap();
        scope["scope"].as_object_mut().unwrap().remove("owner");
        assert!(
            tool_request(
                "run.debug.history_trace",
                json!({"lease":scope,"limit":1,"bytes":4096})
            )
            .is_err()
        );
        history.scope.instance.owner.generation += 1;
        assert!(
            tool_request(
                "run.debug.history_trace",
                json!({"lease":history,"limit":1,"bytes":4096})
            )
            .is_err()
        );
        let kernel: cell_runtime::DebugHistoryLease = DebugHistoryRef {
            scope: DebugScope {
                run: lease.task.instance.owner.run,
                owner: lease.task.instance.owner,
                instance: lease.task.instance,
                invocation: lease.invocation,
                task: lease.task.task,
            },
            generation: 7,
        }
        .into();
        assert_eq!(DebugHistoryRef::from(kernel).generation, 7);
    }
    #[test]
    fn capture_defaults_are_bounded_and_disabled_configuration_is_explicit() {
        let (lease, _, _, _) = context();
        let request = tool_request("run.debug.capture", json!({"run":lease.task.instance.owner.run,"trace_events":0,"trace_bytes":0,"fault_limits":{"frames":0,"values":0,"bytes":0},"capture_faults":false})).unwrap();
        let super::super::Request::Runtime {
            intent:
                super::super::RuntimeIntent::Debug {
                    control: DebugIntent::Capture { history_limits, .. },
                },
        } = request
        else {
            panic!("wrong configuration")
        };
        assert_eq!(history_limits.records, 32);
        assert_eq!(history_limits.bytes, 2 * 1024 * 1024);
        assert!(tool_request("run.debug.capture", json!({"run":lease.task.instance.owner.run,"trace_events":0,"trace_bytes":0,"fault_limits":{"frames":16,"values":64,"bytes":16384},"capture_faults":true,"history_limits":{"records":33,"bytes":2097152}})).is_err());
    }
}
