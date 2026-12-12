//! 蓝图运行时执行限制、挂起恢复载荷、宿主操作规范与 Host trait 定义。

use super::*;

pub type NamedValues = BTreeMap<PortId, Value>;
pub type HostValues = BTreeMap<String, Value>;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExecutionLimits {
    pub steps: u64,
    pub depth: usize,
    pub retained_bytes: usize,
    pub value_bytes: usize,
}
impl Default for ExecutionLimits {
    fn default() -> Self {
        Self {
            steps: 100_000,
            depth: 64,
            retained_bytes: 16 * 1024 * 1024,
            value_bytes: 1024 * 1024,
        }
    }
}
#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct EffectCallId {
    pub invocation: InvocationId,
    pub frame: FrameId,
    pub node: NodeId,
    pub ordinal: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Suspension {
    Delay(Duration),
    WaitEvent {
        event: EventId,
        target: InstanceHandle,
    },
    HostTask {
        ticket: HostTaskHandle,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub enum InvocationState {
    Ready,
    Yielded,
    DebugPaused(Box<crate::DebugPause>),
    Suspended(Suspension),
    Completed(NamedValues),
    Cancelled,
    Faulted(String),
}
#[derive(Clone, Debug, PartialEq)]
pub struct StepResult {
    pub state: InvocationState,
    pub steps_consumed: u32,
}
#[derive(Clone, Debug, PartialEq)]
pub enum ResumePayload {
    LibraryTask {
        ticket: HostTaskHandle,
        result: Result<HostValues, crate::LibraryCallError>,
    },
    DelayElapsed,
    Event {
        event: EventId,
        target: InstanceHandle,
        values: NamedValues,
    },
    HostTask {
        ticket: HostTaskHandle,
        result: Result<HostValues, String>,
    },
}
pub use blueprint_definition::{HostOperation, HostOperationKind};
#[derive(Clone, Debug, PartialEq)]
pub struct HostParameter {
    pub name: String,
    pub ty: ValueType,
    pub object_kind: Option<ObjectKind>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct HostOperationSpec {
    pub operation: HostOperation,
    pub version: u32,
    pub kind: HostOperationKind,
    pub inputs: Vec<HostParameter>,
    pub outputs: Vec<HostParameter>,
}
impl HostOperationSpec {
    pub fn validate(&self) -> Result<(), String> {
        if self.version == 0 || self.kind != self.operation.kind() {
            return Err("host operation version/kind is invalid".into());
        }
        for ports in [&self.inputs, &self.outputs] {
            let mut names = std::collections::BTreeSet::new();
            if ports.len() > 256
                || ports.iter().any(|port| {
                    port.name.is_empty()
                        || port.name.len() > 1024
                        || !names.insert(&port.name)
                        || port.object_kind.is_some() && port.ty != ValueType::Handle
                })
            {
                return Err("host operation port schema is invalid".into());
            }
        }
        Ok(())
    }
}
/// Host tasks distinguish the initiating call from explicit lifetime ownership. M3 uses
/// the invocation owner; application navigation may opt into ApplicationScope later.
#[derive(Clone, Debug)]
pub struct HostTaskRequest {
    pub origin: InvocationScope,
    pub lifecycle_owner: OwnerHandle,
    pub call: EffectCallId,
    pub operation: HostOperation,
    pub arguments: HostValues,
}
/// The runtime owns model state and checks handle liveness and scope. VM never reads Widgets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuntimeMessageChannel {
    Screen,
    Console,
}
#[derive(Clone, PartialEq)]
pub struct RuntimeMessage {
    pub scope: InvocationScope,
    pub call: EffectCallId,
    pub source: SourceLocation,
    pub channel: RuntimeMessageChannel,
    pub text: String,
    pub color: [f32; 4],
    pub duration: Duration,
    pub key: Option<String>,
}
impl std::fmt::Debug for RuntimeMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RuntimeMessage")
            .field("scope", &self.scope)
            .field("call", &self.call)
            .field("source", &self.source)
            .field("channel", &self.channel)
            .field("text", &"<redacted>")
            .field("key", &self.key.as_ref().map(|_| "<redacted>"))
            .field("duration", &self.duration)
            .field("color", &self.color)
            .finish()
    }
}
impl RuntimeMessage {
    /// Payload accounting excludes fixed-size protocol fields.
    pub fn byte_len(&self) -> usize {
        self.text
            .len()
            .saturating_add(self.key.as_ref().map_or(0, String::len))
            .saturating_add(self.call.node.len())
    }
    pub fn validate(&self) -> Result<(), String> {
        self.scope.validate()?;
        if self.call.invocation != self.scope.invocation {
            return Err("runtime message source/scope mismatch".into());
        }
        if self.text.len() > 1024 * 1024
            || self.key.as_ref().is_some_and(|k| k.len() > 1024 * 1024)
            || self.call.node.len() > 1024
            || self.color.iter().any(|v| !v.is_finite())
        {
            return Err("runtime message value/metadata budget exceeded".into());
        }
        Ok(())
    }
}
pub trait Host {
    /// 单调的调度时钟，与 Delay 使用同一时间轴，暂停期间不推进。
    /// 不提供时钟的独立宿主按每次 Delay 恰好按时恢复处理。
    fn active_time(&self) -> Option<Duration> {
        None
    }

    /// 正式宿主按实例、图和节点保存流程状态。独立执行器可使用帧内状态。
    fn flow_state(
        &mut self,
        _scope: &InvocationScope,
        _graph: blueprint_definition::GraphId,
        _node: &str,
    ) -> Result<Option<&mut crate::FlowNodeState>, String> {
        Ok(None)
    }

    fn validate_local_value(
        &mut self,
        _scope: &InvocationScope,
        _value: &Value,
    ) -> Result<(), String> {
        Ok(())
    }
    fn debug_install_identity(
        &self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
    ) -> Result<Option<crate::DebugInstallIdentity>, String> {
        Ok(None)
    }
    /// Receives one effect's complete bounded message batch atomically. Text is
    /// intended for the actual UI/console sink; generic observations redact it.
    fn publish_messages(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _messages: Vec<RuntimeMessage>,
    ) -> Result<(), String> {
        Ok(())
    }

    /// A command queued a structural host change. The scheduler must service
    /// that boundary before any subsequent node or invocation can run.
    fn get_public_property(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _import: blueprint_definition::ImportId,
        _target: RuntimeHandle,
    ) -> Result<Value, String> {
        Err("public property dispatcher unavailable".into())
    }
    fn begin_public_call(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _import: blueprint_definition::ImportId,
        _target: RuntimeHandle,
        _values: NamedValues,
    ) -> Result<HostTaskHandle, String> {
        Err("public call dispatcher unavailable".into())
    }
    /// Resolve the frozen public endpoint without starting work. Runtime owns
    /// the endpoint kind and must revalidate it before accepting the call.
    fn public_call_is_synchronous(
        &self,
        _scope: &InvocationScope,
        _import: blueprint_definition::ImportId,
        _target: RuntimeHandle,
    ) -> Result<bool, String> {
        Ok(false)
    }
    /// Start only a Runtime-validated synchronous public endpoint. The ticket
    /// represents its resumable call chain, never permission for asynchronous work.
    fn begin_synchronous_public_call(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _import: blueprint_definition::ImportId,
        _target: RuntimeHandle,
        _values: NamedValues,
    ) -> Result<HostTaskHandle, String> {
        Err("synchronous public call dispatcher unavailable".into())
    }
    fn subscribe_public_signal(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _import: blueprint_definition::ImportId,
        _target: RuntimeHandle,
        _event: EventId,
    ) -> Result<(), String> {
        Err("public signal dispatcher unavailable".into())
    }
    /// Transient preflight input for a service dispatch. This is cumulative
    /// charged invocation data, not a measurement of physical heap usage.
    fn invocation_retained_bytes(&mut self, _scope: &InvocationScope, _bytes: usize) {}
    fn safe_point_required(&self) -> bool {
        false
    }
    fn variable_get(
        &mut self,
        scope: &InvocationScope,
        variable: VariableId,
    ) -> Result<Value, String>;
    fn variable_set(
        &mut self,
        scope: &InvocationScope,
        variable: VariableId,
        value: Value,
    ) -> Result<(), String>;
    fn self_value(&mut self, scope: &InvocationScope) -> Result<Value, String>;
    fn owner_value(&mut self, scope: &InvocationScope) -> Result<Value, String> {
        Ok(Value::Handle(RuntimeHandle::Owner(scope.owner)))
    }
    fn binding_get(
        &mut self,
        _scope: &InvocationScope,
        _binding: blueprint_definition::BindingId,
    ) -> Result<Value, String> {
        Err("binding has not been resolved by this runtime host".into())
    }
    fn emit_event(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _event: EventId,
        _target: InstanceHandle,
        _values: NamedValues,
    ) -> Result<(), String> {
        Err("event dispatcher unavailable".into())
    }
    /// True synchronous direct Number profile. The short-lived meter is backed
    /// by this invocation's original shared budget, including nested evaluations.
    fn library_sync_number(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &crate::CompiledLibraryCall,
        _input: f64,
        _meter: crate::LibrarySyncMeter,
    ) -> Result<f64, crate::LibraryCallError> {
        Err(crate::LibraryCallError::unavailable())
    }
    fn library_function(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &crate::CompiledLibraryCall,
        _arguments: NamedValues,
    ) -> Result<NamedValues, crate::LibraryCallError> {
        Err(crate::LibraryCallError::unavailable())
    }
    fn begin_library_task(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &crate::CompiledLibraryCall,
        _arguments: NamedValues,
    ) -> Result<HostTaskHandle, crate::LibraryCallError> {
        Err(crate::LibraryCallError::unavailable())
    }
    fn library_public_function(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &crate::CompiledLibraryCall,
        _target: RuntimeHandle,
        _arguments: NamedValues,
    ) -> Result<NamedValues, crate::LibraryCallError> {
        Err(crate::LibraryCallError::new(
            crate::LibraryCallErrorKind::Permission,
            "cell.library.public_context",
            "public context is not authorized",
        ))
    }
    fn begin_library_public_task(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &crate::CompiledLibraryCall,
        _target: RuntimeHandle,
        _arguments: NamedValues,
    ) -> Result<HostTaskHandle, crate::LibraryCallError> {
        Err(crate::LibraryCallError::new(
            crate::LibraryCallErrorKind::Permission,
            "cell.library.public_context",
            "public context is not authorized",
        ))
    }
    fn operation_spec(&self, operation: HostOperation) -> Option<HostOperationSpec>;
    fn state_epoch(&self, scope: &InvocationScope) -> u64;
    fn query(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostValues, String>;
    fn command(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostValues, String>;
    fn begin_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        operation: HostOperation,
        arguments: HostValues,
    ) -> Result<HostTaskHandle, String>;
    fn cancel_task(&mut self, _scope: &InvocationScope, _ticket: HostTaskHandle) {}
}

/// Canonical v1 operation inventory. Publication is a type contract, not implementation status.
/// A runtime must register only operations it implements and match the frozen spec exactly.
pub fn builtin_operation_specs() -> Vec<HostOperationSpec> {
    // Pure utility compatibility entry. Project preparation must pass its own
    // reservation callback to materialize_host_catalog before allocating.
    crate::materialize_host_catalog(&crate::BuiltinHostCatalog, |_| Ok(()))
        .expect("code-owned Host catalog")
}

pub(super) fn public_value_type(ty: blueprint_definition::PinType) -> Result<ValueType, String> {
    use blueprint_definition::PinType as P;
    Ok(match ty {
        P::Boolean => ValueType::Bool,
        P::Integer => ValueType::Int,
        P::Number => ValueType::Float,
        P::String => ValueType::Str,
        P::Text => ValueType::Text,
        P::Name => ValueType::Name,
        P::Color => ValueType::Color,
        P::Vector => ValueType::Vector,
        P::Handle => ValueType::Handle,
        _ => return Err("invalid public type".into()),
    })
}
pub fn builtin_value_type(ty: blueprint_definition::PinType) -> Result<ValueType, String> {
    use blueprint_definition::PinType as P;
    Ok(match ty {
        P::Integer => ValueType::Int,
        P::Number => ValueType::Float,
        P::Boolean => ValueType::Bool,
        P::String => ValueType::Str,
        P::Text => ValueType::Text,
        P::Name => ValueType::Name,
        P::Color => ValueType::Color,
        P::Vector => ValueType::Vector,
        P::Handle => ValueType::Handle,
        P::Resource => ValueType::Resource,
        P::Object => ValueType::Object,
        P::Any => ValueType::Any,
        _ => return Err("named/imported/flow type requires explicit context".into()),
    })
}

