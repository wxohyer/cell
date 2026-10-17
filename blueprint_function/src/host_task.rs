//! Explicit cooperative guest Host Task. Progress originates from the same
//! finite-fold counters as trusted Task observations, then waits for host ACK.
use crate::guest::{GuestLibrary, GuestLibraryDescription, StaticLibrary};
use crate::wire::WireLimits;
use crate::*;
pub const RAW_SECTION_NAME: &str = "cell.blueprint.functions.raw.host.task.v1";
pub const MAX_HOST_REQUESTS: u32 = 32;
pub const MAX_HOST_BYTES: usize = 4096;
pub const REQUEST_BYTES: usize = 24;
pub const REPLY_BYTES: usize = 16;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GuestRequest {
    pub seq: u32,
    pub op: u32,
    pub completed: u64,
    pub total: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostReply {
    pub seq: u32,
    pub status: u32,
    pub ack_completed: u64,
}
fn invalid() -> NodeError {
    NodeError::invalid_input("invalid Host Task exchange")
}
impl GuestRequest {
    pub fn encode(self) -> [u8; 24] {
        let mut b = [0; 24];
        b[..4].copy_from_slice(&self.seq.to_le_bytes());
        b[4..8].copy_from_slice(&self.op.to_le_bytes());
        b[8..16].copy_from_slice(&self.completed.to_le_bytes());
        b[16..].copy_from_slice(&self.total.to_le_bytes());
        b
    }
    pub fn decode(b: &[u8]) -> NodeResult<Self> {
        if b.len() != 24 {
            return Err(invalid());
        }
        let r = Self {
            seq: u32::from_le_bytes(b[..4].try_into().unwrap()),
            op: u32::from_le_bytes(b[4..8].try_into().unwrap()),
            completed: u64::from_le_bytes(b[8..16].try_into().unwrap()),
            total: u64::from_le_bytes(b[16..].try_into().unwrap()),
        };
        if r.seq == 0
            || r.seq > MAX_HOST_REQUESTS
            || r.op != 1
            || r.total == 0
            || r.completed > r.total
        {
            return Err(invalid());
        }
        Ok(r)
    }
}
impl HostReply {
    pub fn encode(self) -> [u8; 16] {
        let mut b = [0; 16];
        b[..4].copy_from_slice(&self.seq.to_le_bytes());
        b[4..8].copy_from_slice(&self.status.to_le_bytes());
        b[8..].copy_from_slice(&self.ack_completed.to_le_bytes());
        b
    }
    pub fn decode(b: &[u8]) -> NodeResult<Self> {
        if b.len() != 16 {
            return Err(invalid());
        }
        let r = Self {
            seq: u32::from_le_bytes(b[..4].try_into().unwrap()),
            status: u32::from_le_bytes(b[4..8].try_into().unwrap()),
            ack_completed: u64::from_le_bytes(b[8..].try_into().unwrap()),
        };
        if r.seq == 0 || r.seq > MAX_HOST_REQUESTS || r.status > 1 {
            return Err(invalid());
        }
        Ok(r)
    }
}
pub fn task_spec(s: &CallableSpec) -> NodeResult<()> {
    {
        crate::native::require_scalar_contract(s)?;
        if s.call_kind != CallableKind::Task
            || s.effect != CallableEffect::Compute
            || s.query_epoch != QueryEpoch::None
            || s.state_model != CallableStateModel::Invocation
            || s.host_context.is_some()
            || s.capabilities != [HOST_PROGRESS_CAPABILITY]
        {
            return Err(NodeError::invalid_contract(
                "Host Task requires exact scalar progress Task",
            ));
        }
        Ok(())
    }
}
fn scalar_projection(s: &CallableSpec) -> NodeResult<CallableSpec> {
    task_spec(s)?;
    let mut s = s.clone();
    s.capabilities.clear();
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
pub const fn host_task_raw_record_len(l: &StaticLibrary) -> usize {
    crate::guest::raw::record::<0>(l, false, true, false, false).position
}
pub const fn encode_host_task_raw_library<const N: usize>(l: &StaticLibrary) -> [u8; N] {
    let w = crate::guest::raw::record::<N>(l, false, true, false, false);
    assert!(w.position == N, "Host Task raw record size mismatch");
    w.bytes
}
pub fn decode_raw_library(b: &[u8]) -> NodeResult<GuestLibraryDescription> {
    crate::guest::raw::decode_profile_host(b, false, true, false, false)
}
pub enum GuestStep {
    Yield(GuestRequest),
    Ready(NodeResult<OwnedOutputs>),
}
/// Exactly one pending request. A failed or duplicate reply consumes the call.
pub struct GuestCall {
    task: NativeTask,
    pending: Option<GuestRequest>,
    last: Option<GuestRequest>,
    finished: bool,
    result: Option<NodeResult<OwnedOutputs>>,
}
impl GuestCall {
    pub fn start(l: &GuestLibrary, entry: u32, a: CallArguments) -> NodeResult<Self> {
        Ok(Self {
            task: l.start_host_task(entry, a)?,
            pending: None,
            last: None,
            finished: false,
            result: None,
        })
    }
    pub fn step(&mut self, reply: Option<HostReply>) -> NodeResult<GuestStep> {
        if self.finished {
            return Err(invalid());
        }
        match (self.pending.take(), reply) {
            (Some(p), Some(r))
                if r.seq == p.seq && r.ack_completed == p.completed && r.status == 0 => {}
            (None, None) => {}
            _ => {
                self.finished = true;
                return Err(NodeError::sdk(
                    NodeErrorKind::PermissionDenied,
                    "Host Task acknowledgement rejected",
                ));
            }
        }
        loop {
            let observations = self.task.drain_observations();
            if !observations.is_empty() {
                if observations.len() != 1 {
                    self.finished = true;
                    return Err(invalid());
                }
                let o = &observations[0];
                let TaskObservationKind::Progress {
                    completed, total, ..
                } = o.kind()
                else {
                    self.finished = true;
                    return Err(invalid());
                };
                let r = GuestRequest {
                    seq: o.sequence().try_into().map_err(|_| invalid())?,
                    op: 1,
                    completed: *completed,
                    total: *total,
                };
                if GuestRequest::decode(&r.encode()).is_err()
                    || self.last.is_some_and(|p| {
                        r.seq != p.seq + 1 || r.total != p.total || r.completed < p.completed
                    })
                {
                    self.finished = true;
                    return Err(invalid());
                }
                self.pending = Some(r);
                self.last = Some(r);
                return Ok(GuestStep::Yield(r));
            }
            if let Some(result) = self.result.take() {
                self.finished = true;
                return Ok(GuestStep::Ready(result));
            }
            match self.task.poll(1) {
                NativeTaskPoll::Pending { .. } => {}
                NativeTaskPoll::Ready { result, .. } => {
                    if result.is_err() {
                        self.finished = true;
                        self.task.drain_observations();
                        return Ok(GuestStep::Ready(result));
                    }
                    // Ready can emit final progress. Keep successful completion until its ACK.
                    self.result = Some(result);
                }
                NativeTaskPoll::Consumed => {
                    self.finished = true;
                    return Err(invalid());
                }
            }
        }
    }
}
#[cfg(target_arch = "wasm32")]
mod abi;
#[cfg(target_arch = "wasm32")]
pub use abi::{allocate, step};
