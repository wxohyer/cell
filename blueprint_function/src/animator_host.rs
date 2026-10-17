//! Once-only external Animator Task exchange. The parent alone owns target,
//! bound source, current read/seek permission and short-lived object proof.
use crate::guest::{GuestLibrary, GuestLibraryDescription, StaticLibrary};
use crate::wire::WireLimits;
use crate::*;
pub const RAW_SECTION_NAME: &str = "cell.blueprint.functions.raw.host.animator.v1";
pub const REQUEST_BYTES: usize = 24;
pub const REPLY_BYTES: usize = 16;
pub const READ_OP: u32 = 4;
pub const SEEK_OP: u32 = 5;
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuestAnimatorRequest {
    pub seq: u32,
    pub op: u32,
    pub value: f64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostAnimatorReply {
    pub seq: u32,
    pub status: u32,
    pub value: f64,
}
fn invalid() -> NodeError {
    NodeError::invalid_input("invalid Animator Host exchange")
}
impl GuestAnimatorRequest {
    pub fn encode(self) -> [u8; 24] {
        let mut b = [0; 24];
        b[..4].copy_from_slice(&self.seq.to_le_bytes());
        b[4..8].copy_from_slice(&self.op.to_le_bytes());
        b[8..16].copy_from_slice(&self.value.to_bits().to_le_bytes());
        b
    }
    pub fn decode(b: &[u8]) -> NodeResult<Self> {
        if b.len() != 24 || b[16..] != [0; 8] {
            return Err(invalid());
        }
        let r = Self {
            seq: u32::from_le_bytes(b[..4].try_into().unwrap()),
            op: u32::from_le_bytes(b[4..8].try_into().unwrap()),
            value: f64::from_bits(u64::from_le_bytes(b[8..16].try_into().unwrap())),
        };
        if r.seq != 1
            || !matches!(r.op, READ_OP | SEEK_OP)
            || !r.value.is_finite()
            || r.value == 0.0 && r.value.to_bits() != 0
            || r.op == READ_OP && r.value.to_bits() != 0
        {
            return Err(invalid());
        }
        Ok(r)
    }
}
impl HostAnimatorReply {
    pub fn encode(self) -> [u8; 16] {
        let mut b = [0; 16];
        b[..4].copy_from_slice(&self.seq.to_le_bytes());
        b[4..8].copy_from_slice(&self.status.to_le_bytes());
        b[8..].copy_from_slice(&self.value.to_bits().to_le_bytes());
        b
    }
    pub fn decode(b: &[u8]) -> NodeResult<Self> {
        if b.len() != 16 {
            return Err(invalid());
        }
        let r = Self {
            seq: u32::from_le_bytes(b[..4].try_into().unwrap()),
            status: u32::from_le_bytes(b[4..8].try_into().unwrap()),
            value: f64::from_bits(u64::from_le_bytes(b[8..].try_into().unwrap())),
        };
        if r.seq != 1
            || r.status > 6
            || !r.value.is_finite()
            || r.value == 0.0 && r.value.to_bits() != 0
            || r.status != 0 && r.value.to_bits() != 0
        {
            return Err(invalid());
        }
        Ok(r)
    }
}
pub fn task_spec(s: &CallableSpec) -> NodeResult<()> {
    let read =
        s.capabilities == ["animator.get_phase"] && s.inputs.is_empty() && s.outputs.len() == 1;
    let write = s.capabilities == ["animator.seek"] && s.inputs.len() == 1 && s.outputs.is_empty();
    if !(read || write)
        || s.host_context
            != Some(HostContextSpec::BoundObject {
                object_kind: HostContextObjectKind::Animator,
            })
        || s.call_kind != CallableKind::Task
        || s.effect != CallableEffect::Write
        || s.state_model != CallableStateModel::Invocation
        || s.query_epoch != QueryEpoch::None
        || !s.parameters.is_empty()
        || !s.errors.is_empty()
        || s.inputs
            .iter()
            .chain(&s.outputs)
            .any(|p| p.value_type != ScalarType::Number)
    {
        return Err(NodeError::invalid_contract(
            "Animator host requires exact one read or write Task",
        ));
    }
    Ok(())
}
pub fn validate_request(s: &CallableSpec, r: &GuestAnimatorRequest) -> NodeResult<()> {
    task_spec(s)?;
    GuestAnimatorRequest::decode(&r.encode())?;
    let cap = if r.op == READ_OP {
        "animator.get_phase"
    } else {
        "animator.seek"
    };
    if s.capabilities != [cap] {
        return Err(NodeError::sdk(
            NodeErrorKind::PermissionDenied,
            "request operation exceeds exact Animator capability",
        ));
    }
    Ok(())
}
pub fn validate_reply(r: &GuestAnimatorRequest, reply: &HostAnimatorReply) -> NodeResult<()> {
    GuestAnimatorRequest::decode(&r.encode())?;
    HostAnimatorReply::decode(&reply.encode())?;
    if reply.seq != r.seq || r.op == SEEK_OP && reply.value.to_bits() != 0 {
        return Err(invalid());
    }
    Ok(())
}
fn scalar_projection(s: &CallableSpec) -> NodeResult<CallableSpec> {
    task_spec(s)?;
    let mut s = s.clone();
    s.capabilities.clear();
    s.host_context = None;
    s.effect = CallableEffect::Compute;
    Ok(s)
}
pub fn encode_request(s: &CallableSpec, a: &CallArguments, l: WireLimits) -> NodeResult<Vec<u8>> {
    crate::wire::encode_request(&scalar_projection(s)?, a, l)
}
pub fn decode_request(s: &CallableSpec, b: &[u8], l: WireLimits) -> NodeResult<CallArguments> {
    crate::wire::decode_request(&scalar_projection(s)?, b, l)
}
pub fn encode_response(
    s: &CallableSpec,
    a: NodeResult<OwnedOutputs>,
    l: WireLimits,
) -> NodeResult<(i32, Vec<u8>)> {
    crate::wire::encode_response(&scalar_projection(s)?, a, l)
}
pub fn decode_response(
    s: &CallableSpec,
    status: i32,
    b: &[u8],
    l: WireLimits,
) -> NodeResult<OwnedOutputs> {
    crate::wire::decode_response(&scalar_projection(s)?, status, b, l)
}
pub const fn animator_raw_record_len(l: &StaticLibrary) -> usize {
    crate::guest::raw::record::<0>(l, false, false, false, true).position
}
pub const fn encode_animator_raw_library<const N: usize>(l: &StaticLibrary) -> [u8; N] {
    let w = crate::guest::raw::record::<N>(l, false, false, false, true);
    assert!(w.position == N, "Animator raw record mismatch");
    w.bytes
}
pub fn decode_raw_library(b: &[u8]) -> NodeResult<GuestLibraryDescription> {
    crate::guest::raw::decode_profile_host(b, false, false, false, true)
}
pub enum GuestStep {
    Yield(GuestAnimatorRequest),
    Ready(NodeResult<OwnedOutputs>),
}
pub struct GuestCall {
    task: NativeTask,
    spec: CallableSpec,
    pending: Option<GuestAnimatorRequest>,
    issued: bool,
    finished: bool,
}
impl GuestCall {
    pub fn start(l: &GuestLibrary, entry: u32, args: CallArguments) -> NodeResult<Self> {
        let spec = l
            .spec()
            .functions
            .get(entry as usize)
            .ok_or_else(invalid)?
            .clone();
        task_spec(&spec)?;
        Ok(Self {
            task: l.start_host_task(entry, args)?,
            spec,
            pending: None,
            issued: false,
            finished: false,
        })
    }
    pub fn step(&mut self, reply: Option<HostAnimatorReply>) -> NodeResult<GuestStep> {
        if self.finished {
            return Err(invalid());
        }
        if let Some(request) = self.pending.take() {
            let Some(reply) = reply else {
                self.finished = true;
                return Err(invalid());
            };
            if let Err(e) = validate_reply(&request, &reply) {
                self.finished = true;
                return Err(e);
            }
            if reply.status == 0 {
                let ack = if request.op == READ_OP {
                    self.task.complete_public_number_read(reply.value)
                } else {
                    self.task.complete_public_number_write(Ok(()))
                };
                if let Err(e) = ack {
                    self.finished = true;
                    return Ok(GuestStep::Ready(Err(e)));
                }
            } else {
                use crate::PublicNumberWriteFailure as F;
                let failure = match reply.status {
                    1 => F::PermissionDenied,
                    2 => F::BudgetExceeded,
                    3 => F::Cancelled,
                    4 => F::ContextUnavailable,
                    5 => F::InvalidInput,
                    _ => F::Protocol,
                };
                let _ = if request.op == READ_OP {
                    self.task.reject_public_number_read(failure)
                } else {
                    self.task.reject_public_number_write(failure)
                };
            }
        } else if reply.is_some() {
            self.finished = true;
            return Err(invalid());
        }
        match self.task.poll(1) {
            NativeTaskPoll::Ready { result, .. } => {
                self.finished = true;
                Ok(GuestStep::Ready(result))
            }
            NativeTaskPoll::Consumed => {
                self.finished = true;
                Err(invalid())
            }
            NativeTaskPoll::Pending { .. } => {
                if self.issued {
                    self.finished = true;
                    return Err(invalid());
                }
                let request = if self.task.take_public_number_read_request() {
                    GuestAnimatorRequest {
                        seq: 1,
                        op: READ_OP,
                        value: 0.0,
                    }
                } else if let Some(value) = self.task.take_public_number_write_request() {
                    GuestAnimatorRequest {
                        seq: 1,
                        op: SEEK_OP,
                        value,
                    }
                } else {
                    self.finished = true;
                    return Err(invalid());
                };
                validate_request(&self.spec, &request)?;
                self.issued = true;
                self.pending = Some(request);
                Ok(GuestStep::Yield(request))
            }
        }
    }
}
#[cfg(target_arch = "wasm32")]
mod abi;
#[cfg(target_arch = "wasm32")]
pub use abi::{allocate, step};
