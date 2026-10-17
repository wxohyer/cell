//! One public Number request, correlated by the parent token. No target, handle,
//! object address, Project, grant or Runtime authority crosses this transport.
pub use crate::controlled_host::Context;
use cell_blueprint_function::{CallableSpec, NodeError, NodeResult, public_number_host as sdk};
pub const TOKEN_BYTES: usize = 32;
pub const REQUEST_BYTES: usize = TOKEN_BYTES + 24;
pub const REPLY_BYTES: usize = TOKEN_BYTES + 16;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Request {
    context: Context,
    guest: [u8; 24],
}
impl Request {
    pub fn context(&self) -> Context {
        self.context
    }
    pub fn guest(&self) -> NodeResult<sdk::GuestNumberRequest> {
        sdk::GuestNumberRequest::decode(&self.guest)
    }
    pub fn encode(&self) -> [u8; REQUEST_BYTES] {
        let mut bytes = [0; REQUEST_BYTES];
        bytes[..TOKEN_BYTES].copy_from_slice(self.context.token());
        bytes[TOKEN_BYTES..].copy_from_slice(&self.guest);
        bytes
    }
    pub fn response(&self, status: u32, value: f64) -> NodeResult<Response> {
        let request = self.guest()?;
        let reply = sdk::HostNumberReply {
            seq: request.seq,
            status,
            value,
        };
        sdk::validate_reply(&request, &reply)?;
        Ok(Response {
            context: self.context,
            guest: reply.encode(),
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
    pub fn reply(&self) -> NodeResult<sdk::HostNumberReply> {
        sdk::HostNumberReply::decode(&self.guest)
    }
    pub fn decode(request: &Request, bytes: &[u8]) -> NodeResult<Self> {
        if bytes.len() != REPLY_BYTES || bytes[..TOKEN_BYTES] != request.context.token()[..] {
            return Err(invalid("Number reply token/length differs"));
        }
        let reply = sdk::HostNumberReply::decode(&bytes[TOKEN_BYTES..])?;
        sdk::validate_reply(&request.guest()?, &reply)?;
        Ok(Self {
            context: request.context,
            guest: bytes[TOKEN_BYTES..].try_into().unwrap(),
        })
    }
}
pub(crate) struct Session {
    context: Context,
    spec: CallableSpec,
    seen: bool,
}
impl Session {
    pub(crate) fn new(context: Context, spec: CallableSpec) -> Self {
        Self {
            context,
            spec,
            seen: false,
        }
    }
    pub(crate) fn request(&mut self, bytes: &[u8]) -> NodeResult<Request> {
        if self.seen
            || bytes.len() != REQUEST_BYTES
            || bytes[..TOKEN_BYTES] != self.context.token()[..]
        {
            return Err(invalid("Number request token/count/length differs"));
        }
        let request = sdk::GuestNumberRequest::decode(&bytes[TOKEN_BYTES..])?;
        sdk::validate_request(&self.spec, &request)?;
        self.seen = true;
        Ok(Request {
            context: self.context,
            guest: bytes[TOKEN_BYTES..].try_into().unwrap(),
        })
    }
    pub(crate) fn guest_request(&mut self, guest: &[u8]) -> NodeResult<Request> {
        if guest.len() != 24 {
            return Err(invalid("Number guest request must be 24 bytes"));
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
#[path = "../tests/support/number_faults.rs"]
mod number_fixtures;
#[cfg(test)]
mod tests {
    use super::number_fixtures as faults;
    use super::*;
    fn wire(op: u32, value: f64) -> [u8; REQUEST_BYTES] {
        let mut bytes = [0; REQUEST_BYTES];
        bytes[..32].copy_from_slice(&[8; 32]);
        bytes[32..].copy_from_slice(&sdk::GuestNumberRequest { seq: 1, op, value }.encode());
        bytes
    }
    #[test]
    fn original_spec_op_and_once_gate_precede_parent_dispatch() {
        let module = faults::module("read");
        let spec = module.section().library.functions[0].clone();
        let mut session = Session::new(Context::new([8; 32]).unwrap(), spec);
        assert!(session.request(&wire(3, 0.75)).is_err());
        let mut wrong = wire(2, 0.0);
        wrong[0] = 7;
        assert!(session.request(&wrong).is_err());
        let request = session.request(&wire(2, 0.0)).unwrap();
        assert!(session.request(&wire(2, 0.0)).is_err());
        let response = request.response(0, 42.25).unwrap();
        assert_eq!(response.reply().unwrap().value, 42.25);
        let mut raw = response.encode();
        raw[0] = 7;
        assert!(Response::decode(&request, &raw).is_err());
        assert!(request.response(1, 1.0).is_err());
        assert!(request.response(7, 0.0).is_err());
    }
    #[test]
    fn write_ack_is_zero_and_each_failure_remains_typed() {
        let module = faults::module("write");
        let spec = module.section().library.functions[0].clone();
        let mut session = Session::new(Context::new([8; 32]).unwrap(), spec);
        let request = session.request(&wire(3, 0.75)).unwrap();
        assert!(request.response(0, 0.75).is_err());
        for status in 0..=6 {
            let reply = request.response(status, 0.0).unwrap();
            assert_eq!(reply.reply().unwrap().status, status);
            assert_eq!(reply.guest_bytes().len(), 16);
        }
    }
}
