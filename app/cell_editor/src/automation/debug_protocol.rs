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
        }
    }
    pub fn run(&self) -> blueprint::RunId {
        match self {
            Self::AuthorizeReadback { run, .. } | Self::Targets { run, .. } => *run,
            Self::Pause { task } => task.instance.owner.run,
            Self::Continue { lease }
            | Self::StepInto { lease }
            | Self::StepOver { lease }
            | Self::StepOut { lease }
            | Self::Cancel { lease }
            | Self::Frames { lease, .. }
            | Self::Variables { lease, .. } => lease.task.instance.owner.run,
            Self::Breakpoints { instance, .. } => instance.owner.run,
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
            | Self::Variables { lease, .. } => Some(lease),
            _ => None,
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
