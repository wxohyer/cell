//! A closed read/checked-author client boundary over the existing Editor transport.
//!
//! NativeTransport connects to a running Editor; LocalTransport uses the same
//! request facade with a narrower independent read-only policy. The private
//! request field admits only reads and context-bound author requests, including
//! requests decoded from the raw `request` command. Legacy writes cannot cross it.
use cell_editor_host::automation::{self, BridgeError, Instance, NativeClient, Reply, Request};
use cell_editor_host::{
    publication_delivery::NativeOutput, publication_service::PublicationProfile,
};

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

    /// Enforce the independent C3 capability set before opening a provider.
    pub fn require_local_read(&self) -> Result<(), BridgeError> {
        match self.0 {
            Request::Attach
            | Request::State
            | Request::Capabilities
            | Request::AgentCapabilities
            | Request::AgentQuery { .. }
            | Request::Catalog { .. }
            | Request::Query { .. }
            | Request::Discover { .. }
            | Request::Entrypoint { .. }
            | Request::ProjectSettings { .. }
            | Request::ProjectSettingsSource { .. }
            | Request::ProjectResourceArchiveSource { .. }
            | Request::ProjectAssetPathsSource { .. }
            | Request::ProjectFoldersSource { .. } => Ok(()),
            _ => Err(BridgeError::unsupported(
                "independent C3 projects support reads only; authoring and long-lived operation receipts require a connected session",
            )),
        }
    }

    pub fn into_request(self) -> Request {
        self.0
    }
}

impl TryFrom<Request> for CheckedRequest {
    type Error = BridgeError;

    fn try_from(request: Request) -> Result<Self, Self::Error> {
        match request {
            Request::SessionResult { .. } => Ok(Self(request)),
            Request::Runtime {
                intent: automation::RuntimeIntent::HeadlessGraphTrial { .. },
            } => Err(BridgeError::unsupported(
                "internal graph-trial RuntimeIntent is not a CLI capability; use the independent Checked headless_graph_trial request",
            )),
            Request::Attach
            | Request::State
            | Request::Capabilities
            | Request::AgentCapabilities
            | Request::AgentQuery { .. }
            | Request::Catalog { .. }
            | Request::Query { .. }
            | Request::Discover { .. }
            | Request::Entrypoint { .. }
            | Request::Operation { .. }
            | Request::OperationAck { .. }
            | Request::CancelPrepared { .. }
            | Request::SessionStatus
            | Request::RecoveryCandidates
            | Request::ProjectSettings { .. }
            | Request::ProjectSettingsSource { .. }
            | Request::ProjectResourceArchiveSource { .. }
            | Request::ProjectAssetPathsSource { .. }
            | Request::ProjectFoldersSource { .. }
            | Request::FunctionPackageCatalog { .. }
            | Request::Project { .. } => Ok(Self(request)),
            Request::Runtime { .. } | Request::FunctionPackageExecution { .. }
                if cfg!(feature = "runtime") =>
            {
                Ok(Self(request))
            }
            Request::Checked {
                request: ref inner, ..
            } if matches!(
                inner.as_ref(),
                Request::Prepare { .. }
                    | Request::Apply { .. }
                    | Request::SaveAll { .. }
                    | Request::SaveDocument { .. }
                    | Request::History { .. }
                    | Request::SaveSettings { .. }
                    | Request::DiscardAll { .. }
                    | Request::SessionClose { .. }
                    | Request::RecoveryRestore { .. }
                    | Request::RecoveryReconcile { .. }
                    | Request::ValidateSaved { .. }
                    | Request::PublishSaved { .. }
                    | Request::Import3dPrepare { .. }
                    | Request::Import3dCancel { .. }
                    | Request::FunctionPackagePrepare { .. }
                    | Request::FunctionPackageCancel { .. }
                    | Request::ResourcePackagePrepare { .. }
                    | Request::ResourcePackageCancel { .. }
                    | Request::ResourcePackageExport { .. }
            ) || (cfg!(feature = "runtime")
                && matches!(
                    inner.as_ref(),
                    Request::Runtime {
                        intent: automation::RuntimeIntent::Start { .. }
                            | automation::RuntimeIntent::TestUi { .. }
                    }
                ))
                || (cfg!(feature = "runtime")
                    && matches!(inner.as_ref(), Request::HeadlessGraphTrial { .. })) =>
            {
                Ok(Self(request))
            }
            _ => Err(BridgeError::unsupported(
                "CLI supports reads, checked author/session/recovery and feature-enabled original runtime requests only; legacy writes and arbitrary view/MCP controls are unavailable",
            )),
        }
    }
}

/// Injectable transport. Tests can supply receipts and failures without
/// starting a window, socket server or a second project authority.
pub trait Transport {
    fn instances(&mut self) -> Result<Vec<Instance>, BridgeError>;
    fn select_instance(&mut self, selected: Option<&str>) -> Result<Instance, BridgeError>;
    fn sessions(&mut self) -> Result<Vec<Instance>, BridgeError> {
        Err(BridgeError::unsupported(
            "this transport does not discover headless sessions",
        ))
    }
    fn select_session(&mut self, _selected: &str) -> Result<Instance, BridgeError> {
        Err(BridgeError::unsupported(
            "this transport does not connect headless sessions",
        ))
    }
    /// Trusted one-shot read-only adapter. Never a Native wire request and
    /// never a fallback for an explicitly supplied connected source baseline.
    fn local_publication(
        &mut self,
        _profile: PublicationProfile,
        _output: Option<NativeOutput>,
    ) -> Reply {
        Err(BridgeError::unsupported(
            "this transport has no trusted CurrentSaved publication binding",
        ))
    }
    /// Standalone lifecycle creation returns a terminal Provider result, never
    /// a claim that this one-shot frontend hosts a live session.
    fn local_resource_export(
        &mut self,
        _selection: Vec<cell_project::ProjectEntryRef>,
        _output: cell_editor_host::resource_exchange_delivery::NativeOutput,
    ) -> Reply {
        Err(BridgeError::unsupported(
            "this transport has no trusted CurrentSaved resource export adapter",
        ))
    }

    fn local_recover_creation(
        &mut self,
        _request: cell_project::ProjectCreationRecoveryRequest,
    ) -> Reply {
        Err(BridgeError::unsupported(
            "this transport has no trusted closed creation recovery adapter",
        ))
    }
    fn local_create(&mut self, _name: String) -> Reply {
        Err(BridgeError::unsupported(
            "this transport has no trusted standalone create adapter",
        ))
    }
    fn local_create_with_profile(&mut self, name: String, profile: Option<String>) -> Reply {
        match profile {
            None => self.local_create(name),
            Some(_) => Err(BridgeError::unsupported(
                "this transport has no explicit creation-profile lifecycle adapter",
            )),
        }
    }
    fn request(&mut self, instance: &Instance, request: ReadRequest) -> Reply;
    /// The protocol declaration used before submitting an exact-context request.
    fn checked_host_capabilities(&mut self, instance: &Instance, agent: bool) -> Reply {
        self.request(instance, checked_capabilities_request(agent))
    }
    fn wait_operation(&mut self, instance: &Instance, operation: &str, timeout_ms: u64) -> Reply;
    /// A standalone receipt read can refer to an earlier project installation,
    /// which deliberately rotates the Host's grant while the receipt settles.
    fn wait_operation_across_generations(
        &mut self,
        instance: &Instance,
        operation: &str,
        timeout_ms: u64,
    ) -> Reply {
        self.wait_operation(instance, operation, timeout_ms)
    }
}

fn checked_capabilities_request(agent: bool) -> CheckedRequest {
    CheckedRequest(if agent {
        Request::AgentCapabilities
    } else {
        Request::Capabilities
    })
}

/// Construct one transport per CLI invocation.
#[derive(Default)]
pub struct NativeTransport {
    client: NativeClient,
}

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

    fn sessions(&mut self) -> Result<Vec<Instance>, BridgeError> {
        automation::sessions()
    }

    fn select_session(&mut self, selected: &str) -> Result<Instance, BridgeError> {
        self.client.select_session(selected)
    }

    fn request(&mut self, instance: &Instance, request: ReadRequest) -> Reply {
        self.client.request(instance, request.into_request())
    }

    fn checked_host_capabilities(&mut self, instance: &Instance, agent: bool) -> Reply {
        match self.client.checked_capabilities(instance)? {
            Some(capabilities)
                if capabilities["strict_author_context"].is_boolean()
                    && capabilities["checked_request_method"].is_string() =>
            {
                Ok(capabilities)
            }
            // Old Hosts can still supply this protocol declaration through the
            // original explicit capability query on the verified connection.
            _ => self.request(instance, checked_capabilities_request(agent)),
        }
    }

    fn wait_operation(&mut self, instance: &Instance, operation: &str, timeout_ms: u64) -> Reply {
        self.client.wait_operation(instance, operation, timeout_ms)
    }

    fn wait_operation_across_generations(
        &mut self,
        instance: &Instance,
        operation: &str,
        timeout_ms: u64,
    ) -> Reply {
        automation::mcp::wait_operation(instance, operation, timeout_ms)
    }
}

#[cfg(test)]
mod creation_profile_tests {
    use super::*;
    #[derive(Default)]
    struct EmptyCreateOnly(usize);
    impl Transport for EmptyCreateOnly {
        fn instances(&mut self) -> Result<Vec<Instance>, BridgeError> {
            unreachable!()
        }
        fn select_instance(&mut self, _: Option<&str>) -> Result<Instance, BridgeError> {
            unreachable!()
        }
        fn request(&mut self, _: &Instance, _: ReadRequest) -> Reply {
            unreachable!()
        }
        fn wait_operation(&mut self, _: &Instance, _: &str, _: u64) -> Reply {
            unreachable!()
        }
        fn local_create(&mut self, name: String) -> Reply {
            self.0 += 1;
            Ok(serde_json::json!({"name":name}))
        }
    }
    #[test]
    fn explicit_profile_cannot_silently_fall_back_to_empty_create() {
        let mut transport = EmptyCreateOnly::default();
        let error = transport
            .local_create_with_profile("Pair".into(), Some("registered.v1".into()))
            .unwrap_err();
        assert_eq!(error.code, "unsupported");
        assert_eq!(transport.0, 0);
        assert_eq!(
            transport
                .local_create_with_profile("Empty".into(), None)
                .unwrap()["name"],
            "Empty"
        );
        assert_eq!(transport.0, 1);
    }
}
