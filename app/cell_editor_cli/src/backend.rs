//! A closed read-only client boundary over the existing Editor transport.
//!
//! This module never creates a ProjectSession or starts an Editor. The private
//! request field prevents a backend implementation from receiving a write through
//! this facade, including requests decoded from the raw `request` command.
use cell_editor::automation::{self, BridgeError, Instance, Reply, Request};

#[derive(Clone, Debug)]
pub struct ReadRequest(Request);

impl ReadRequest {
    pub fn as_request(&self) -> &Request {
        &self.0
    }

    pub fn into_request(self) -> Request {
        self.0
    }
}

impl TryFrom<Request> for ReadRequest {
    type Error = BridgeError;

    fn try_from(request: Request) -> Result<Self, Self::Error> {
        match request {
            Request::Attach
            | Request::State
            | Request::Capabilities
            | Request::Catalog { .. }
            | Request::Query { .. }
            | Request::Discover { .. }
            | Request::Entrypoint { .. }
            | Request::Operation { .. } => Ok(Self(request)),
            _ => Err(BridgeError::unsupported(
                "C1 only supports attach, state, capabilities, catalog, query, discover, entrypoint and operation reads; author writes, MCP and runtime/view controls require a later stage",
            )),
        }
    }
}

/// Injectable read-only transport. Tests can supply receipts and failures without
/// starting a window, socket server or a second project authority.
pub trait Transport {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError>;
    fn select_instance(&mut self, selected: Option<&str>) -> Result<Instance, BridgeError>;
    fn request(&mut self, instance: &Instance, request: ReadRequest) -> Reply;
    fn wait_operation(&mut self, instance: &Instance, operation: &str, timeout_ms: u64) -> Reply;
}

#[derive(Default)]
pub struct NativeTransport;

impl Transport for NativeTransport {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
        automation::instances()
    }

    fn select_instance(&mut self, selected: Option<&str>) -> Result<Instance, BridgeError> {
        automation::mcp::select_instance(selected).map_err(|error| {
            // The Bridge reports ambiguous discovery as invalid_request. The new
            // CLI has a dedicated connection exit status; retain Bridge behavior
            // by translating only at this client boundary.
            if error.code == "invalid_request" {
                BridgeError::new("instance_unavailable", error.message)
            } else {
                error
            }
        })
    }

    fn request(&mut self, instance: &Instance, request: ReadRequest) -> Reply {
        automation::request(instance, request.into_request())
    }

    fn wait_operation(&mut self, instance: &Instance, operation: &str, timeout_ms: u64) -> Reply {
        automation::mcp::wait_operation(instance, operation, timeout_ms)
    }
}
