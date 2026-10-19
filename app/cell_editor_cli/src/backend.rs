//! A closed read/checked-author client boundary over the existing Editor transport.
//!
//! This module never creates a ProjectSession or starts an Editor. The private
//! request field admits only reads and context-bound author requests, including
//! requests decoded from the raw `request` command. Legacy writes cannot cross it.
use cell_editor::automation::{self, BridgeError, Instance, Reply, Request};

#[derive(Clone, Debug)]
pub struct CheckedRequest(Request);

/// Compatibility name for callers of the original injectable C1 transport.
pub type ReadRequest = CheckedRequest;

impl CheckedRequest {
    pub fn as_request(&self) -> &Request {
        &self.0
    }

    pub fn requires_checked_host(&self) -> bool {
        matches!(self.0, Request::Checked { .. })
    }

    pub fn into_request(self) -> Request {
        self.0
    }
}

impl TryFrom<Request> for CheckedRequest {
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
            Request::Checked {
                request: ref inner, ..
            } if matches!(
                inner.as_ref(),
                Request::Prepare { .. }
                    | Request::Apply { .. }
                    | Request::SaveAll { .. }
                    | Request::SaveDocument { .. }
                    | Request::History { .. }
            ) =>
            {
                Ok(Self(request))
            }
            _ => Err(BridgeError::unsupported(
                "C2 supports read requests and checked prepare/apply/save/history only; legacy writes, MCP and runtime/view controls are unavailable",
            )),
        }
    }
}

/// Injectable transport. Tests can supply receipts and failures without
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
