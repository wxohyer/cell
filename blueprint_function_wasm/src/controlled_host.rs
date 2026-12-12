//! Bounded progress transport only. Tokens correlate one parent-owned context;
//! possession alone never authorizes a Run, scope, package or Host operation.
use cell_blueprint_function::{NodeError, NodeResult, host_task};
pub const TOKEN_BYTES: usize = 32;
pub const REQUEST_BYTES: usize = TOKEN_BYTES + 24;
pub const REPLY_BYTES: usize = TOKEN_BYTES + 16;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Context([u8; TOKEN_BYTES]);
impl Context {
    pub fn new(token: [u8; TOKEN_BYTES]) -> NodeResult<Self> {
        if token == [0; TOKEN_BYTES] {
            return Err(invalid("zero Host context token"));
        }
        Ok(Self(token))
    }
    pub fn token(&self) -> &[u8; TOKEN_BYTES] {
        &self.0
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request {
    context: Context,
    guest: [u8; 24],
}
impl Request {
    pub fn guest(&self) -> NodeResult<host_task::GuestRequest> {
        host_task::GuestRequest::decode(&self.guest)
    }
    pub fn context(&self) -> Context {
        self.context
    }
    pub fn encode(&self) -> [u8; REQUEST_BYTES] {
        let mut bytes = [0; REQUEST_BYTES];
        bytes[..TOKEN_BYTES].copy_from_slice(self.context.token());
        bytes[TOKEN_BYTES..].copy_from_slice(&self.guest);
        bytes
    }
    pub fn response(&self, accepted: bool) -> NodeResult<Response> {
        let request = self.guest()?;
        let guest = host_task::HostReply {
            seq: request.seq,
            status: u32::from(!accepted),
            ack_completed: request.completed,
        }
        .encode();
        Ok(Response {
            context: self.context,
            guest,
        })
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Response {
    context: Context,
    guest: [u8; 16],
}
impl Response {
    pub fn encode(&self) -> [u8; REPLY_BYTES] {
        let mut bytes = [0; REPLY_BYTES];
        bytes[..TOKEN_BYTES].copy_from_slice(self.context.token());
        bytes[TOKEN_BYTES..].copy_from_slice(&self.guest);
        bytes
    }
    pub fn guest_bytes(&self) -> &[u8; 16] {
        &self.guest
    }
    pub fn decode(request: &Request, bytes: &[u8]) -> NodeResult<Self> {
        if bytes.len() != REPLY_BYTES || bytes[..TOKEN_BYTES] != request.context.0 {
            return Err(invalid("Host reply context/length differs"));
        }
        let guest = host_task::HostReply::decode(&bytes[TOKEN_BYTES..])?;
        let original = request.guest()?;
        if guest.seq != original.seq || guest.ack_completed != original.completed {
            return Err(invalid(
                "Host reply differs from outstanding progress request",
            ));
        }
        Ok(Self {
            context: request.context,
            guest: bytes[TOKEN_BYTES..]
                .try_into()
                .map_err(|_| invalid("Host reply length differs"))?,
        })
    }
    pub fn accepted(&self) -> NodeResult<bool> {
        Ok(host_task::HostReply::decode(&self.guest)?.status == 0)
    }
}
/// One admitted call's transport budget; no second queue and no Runtime handles.
#[cfg(any(
    test,
    all(unix, not(target_arch = "wasm32"), feature = "native-process"),
    all(target_arch = "wasm32", feature = "web-backend")
))]
pub(crate) struct Session {
    context: Context,
    count: u32,
    completed: u64,
    total: Option<u64>,
    bytes: usize,
}
#[cfg(any(
    test,
    all(unix, not(target_arch = "wasm32"), feature = "native-process"),
    all(target_arch = "wasm32", feature = "web-backend")
))]
impl Session {
    pub(crate) fn new(context: Context) -> Self {
        Self {
            context,
            count: 0,
            completed: 0,
            total: None,
            bytes: 0,
        }
    }
    pub(crate) fn request(&mut self, bytes: &[u8]) -> NodeResult<Request> {
        if bytes.len() != REQUEST_BYTES || bytes[..TOKEN_BYTES] != self.context.0 {
            return Err(invalid("Host request context/length differs"));
        }
        let request = host_task::GuestRequest::decode(&bytes[TOKEN_BYTES..])?;
        let charged = self
            .bytes
            .checked_add(REQUEST_BYTES + REPLY_BYTES)
            .filter(|n| *n <= host_task::MAX_HOST_BYTES)
            .ok_or_else(|| invalid("Host cumulative byte budget exceeded"))?;
        if self.count >= host_task::MAX_HOST_REQUESTS
            || request.seq != self.count + 1
            || request.completed < self.completed
            || self.total.is_some_and(|total| total != request.total)
        {
            return Err(invalid("Host request count/order/progress differs"));
        }
        self.count += 1;
        self.completed = request.completed;
        self.total = Some(request.total);
        self.bytes = charged;
        Ok(Request {
            context: self.context,
            guest: bytes[TOKEN_BYTES..]
                .try_into()
                .map_err(|_| invalid("Host request length differs"))?,
        })
    }
    #[cfg(all(unix, not(target_arch = "wasm32"), feature = "native-process-profiles"))]
    pub(crate) fn guest_request(&mut self, guest: &[u8]) -> NodeResult<Request> {
        if guest.len() != 24 {
            return Err(invalid("guest Host request length differs"));
        }
        let mut bytes = [0; REQUEST_BYTES];
        bytes[..TOKEN_BYTES].copy_from_slice(self.context.token());
        bytes[TOKEN_BYTES..].copy_from_slice(guest);
        self.request(&bytes)
    }
}
fn invalid(message: &str) -> NodeError {
    NodeError::invalid_input(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn progress(seq: u32, completed: u64, total: u64) -> [u8; REQUEST_BYTES] {
        let mut bytes = [0; REQUEST_BYTES];
        bytes[..TOKEN_BYTES].copy_from_slice(&[8; 32]);
        bytes[TOKEN_BYTES..].copy_from_slice(
            &host_task::GuestRequest {
                seq,
                op: 1,
                completed,
                total,
            }
            .encode(),
        );
        bytes
    }
    #[test]
    fn exact_context_sequence_counters_and_reply_are_not_guest_authority() {
        let mut session = Session::new(Context::new([8; 32]).unwrap());
        assert!(Context::new([0; 32]).is_err());
        let mut wrong = progress(1, 1, 2);
        wrong[0] = 0;
        assert!(session.request(&wrong).is_err());
        assert!(session.request(&progress(2, 1, 2)).is_err());
        let request = session.request(&progress(1, 1, 2)).unwrap();
        assert!(session.request(&progress(1, 1, 2)).is_err());
        assert!(session.request(&progress(2, 0, 2)).is_err());
        assert!(session.request(&progress(2, 2, 3)).is_err());
        let accepted = request.response(true).unwrap();
        assert!(accepted.accepted().unwrap());
        let mut reply = accepted.encode();
        reply[0] = 1;
        assert!(Response::decode(&request, &reply).is_err());
        let mut reply = accepted.encode();
        reply[TOKEN_BYTES] = 2;
        assert!(Response::decode(&request, &reply).is_err());
        let mut reply = accepted.encode();
        reply[TOKEN_BYTES + 8] = 2;
        assert!(Response::decode(&request, &reply).is_err());
        assert!(!request.response(false).unwrap().accepted().unwrap());
        session.request(&progress(2, 2, 2)).unwrap();
    }
    #[test]
    fn request_and_byte_budgets_are_fixed_before_reservation() {
        let mut session = Session::new(Context::new([8; 32]).unwrap());
        for sequence in 1..=host_task::MAX_HOST_REQUESTS {
            session
                .request(&progress(sequence, sequence as u64, 32))
                .unwrap();
        }
        assert_eq!(session.bytes, 32 * (REQUEST_BYTES + REPLY_BYTES));
        assert!(session.bytes <= host_task::MAX_HOST_BYTES);
        assert!(session.request(&progress(33, 32, 32)).is_err());
        assert!(session.request(&vec![0; REQUEST_BYTES + 1]).is_err());
    }
}
