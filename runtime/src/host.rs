use blueprint::*;
/// Runtime-derived constraints for each scoped library call. A context adapter
/// must reject structural/lifecycle operations when the policy forbids them.
#[derive(Clone, Copy, Debug)]
pub struct LibraryHostPolicy {
    pub(crate) allow_lifecycle_effects: bool,
}
impl LibraryHostPolicy {
    pub fn lifecycle_effects_allowed(self) -> bool {
        self.allow_lifecycle_effects
    }
}
/// Platform adapters have no author-write API. Static mounting happens before Ready.
pub trait HostDispatcher {
    /// Metadata/constructors never approve themselves. Trusted application
    /// adapters match full identity, publication, provenance and declarations.
    fn authorize_library_type_closure(
        &self,
        _run: RunId,
        _candidate: &crate::LibraryTypeClosureCandidate,
    ) -> Result<(), LibraryCallError> {
        Err(LibraryCallError::new(
            LibraryCallErrorKind::Permission,
            "cell.library.type_permission",
            "library type closure is not approved by a frozen catalog",
        ))
    }

    /// Temporarily authorize only this exact VM invocation's effects during StopWorld.
    fn debug_step_enter(&mut self, _scope: &InvocationScope) -> Result<(), String> {
        Ok(())
    }
    fn debug_step_leave(&mut self, _scope: &InvocationScope) {}

    /// Return only the pending plan created by this exact accepted VM effect.
    fn debug_install_identity(
        &self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
    ) -> Result<Option<DebugInstallIdentity>, String> {
        Ok(None)
    }

    /// One effect's validated complete batch. The concrete application owns its
    /// bounded display store; generic observations must not disclose text.
    fn publish_messages(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _messages: Vec<RuntimeMessage>,
    ) -> Result<(), String> {
        Ok(())
    }
    /// Lifetime policy is declared before begin_task effects. Application must be
    /// a real ready ancestor; default behavior remains invocation-scoped.
    fn task_lifetime(
        &self,
        _scope: &InvocationScope,
        _operation: HostOperation,
    ) -> crate::HostTaskLifetime {
        crate::HostTaskLifetime::Invocation
    }
    fn cancel_task_with_disposition(
        &mut self,
        scope: &InvocationScope,
        ticket: HostTaskHandle,
        disposition: crate::CancelDisposition,
    ) {
        if disposition == crate::CancelDisposition::CancelWork {
            self.cancel_task(scope, ticket);
        }
    }
    /// A queued lifecycle effect must be installed outside the VM borrow before continuation.
    fn safe_point_required(&self) -> bool {
        false
    }
    /// Validate actual registered implementation and its capability grant. Query
    /// implementations must participate in RunSession::notify_library_query_changed.
    fn authorize_library_call(
        &self,
        _scope: &InvocationScope,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        if binding.spec().capabilities.is_empty() {
            Ok(())
        } else {
            Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "cell.library.capability",
                "library capability grant is unavailable",
            ))
        }
    }
    /// Current central policy must approve this exact suspended call, not guest metadata.
    fn authorize_library_observations(
        &self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        Err(crate::library_observations::observation_permission())
    }
    /// Receives an already validated and charged candidate. Default is fail closed.
    fn publish_library_observation(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _source: &SourceLocation,
        _observation: crate::LibraryObservation,
    ) -> Result<(), LibraryCallError> {
        Err(crate::library_observations::observation_permission())
    }
    fn library_sync_number(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &CompiledLibraryCall,
        _input: f64,
        _meter: blueprint::LibrarySyncMeter,
    ) -> Result<f64, LibraryCallError> {
        Err(LibraryCallError::unavailable())
    }
    fn library_function(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &CompiledLibraryCall,
        _arguments: NamedValues,
        _policy: LibraryHostPolicy,
    ) -> Result<NamedValues, LibraryCallError> {
        Err(LibraryCallError::unavailable())
    }
    /// One exact, Runtime-resolved object borrowed only for this synchronous call.
    /// A descriptor or object ID does not grant permission; composition roots
    /// must approve the current exact binding and its live read/write grant.
    fn library_bound_function(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &CompiledLibraryCall,
        _arguments: NamedValues,
        _context: &crate::LibraryObjectContext<'_>,
        _policy: LibraryHostPolicy,
    ) -> Result<NamedValues, LibraryCallError> {
        Err(LibraryCallError::new(
            LibraryCallErrorKind::Permission,
            "cell.library.object_permission",
            "bound library context is not authorized",
        ))
    }
    fn library_animator_task_operation(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &CompiledLibraryCall,
        _operation: crate::LibraryAnimatorTaskOperation,
        _context: &crate::LibraryObjectContext<'_>,
    ) -> Result<f64, LibraryCallError> {
        Err(LibraryCallError::new(
            LibraryCallErrorKind::Permission,
            "cell.library.animator_task_permission",
            "Animator Task operation is not authorized",
        ))
    }
    /// One borrowed, Runtime-resolved UI public Number variable. Default policy
    /// denies access; the application must approve the exact frozen read grant.
    fn library_public_number_function(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &CompiledLibraryCall,
        _arguments: NamedValues,
        _context: &crate::LibraryPublicNumberContext<'_>,
    ) -> Result<NamedValues, LibraryCallError> {
        Err(LibraryCallError::new(
            LibraryCallErrorKind::Permission,
            "cell.library.public_number_permission",
            "public Number context is not authorized",
        ))
    }
    fn begin_library_task(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _binding: &CompiledLibraryCall,
        _arguments: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        Err(LibraryCallError::unavailable())
    }
    fn operation_spec(&self, _operation: HostOperation) -> Option<HostOperationSpec> {
        None
    }
    fn prepare_owner(
        &mut self,
        _owner: OwnerHandle,
        _kind: crate::OwnerKind,
        _parent: Option<OwnerHandle>,
    ) -> Result<(), String> {
        Ok(())
    }
    fn mount_owner(&mut self, _owner: OwnerHandle) -> Result<(), String> {
        Ok(())
    }
    fn retire_owner(&mut self, _owner: OwnerHandle) {}
    fn query(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _operation: HostOperation,
        _arguments: HostValues,
    ) -> Result<HostValues, String> {
        Err("host query unavailable".into())
    }
    fn command(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _operation: HostOperation,
        _arguments: HostValues,
    ) -> Result<HostValues, String> {
        Err("host command unavailable".into())
    }
    fn begin_task(
        &mut self,
        _scope: &InvocationScope,
        _call: &EffectCallId,
        _operation: HostOperation,
        _arguments: HostValues,
    ) -> Result<HostTaskHandle, String> {
        Err("host task unavailable".into())
    }
    fn cancel_task(&mut self, _scope: &InvocationScope, _ticket: HostTaskHandle) {}
}
#[derive(Default)]
pub struct NullHost;
impl HostDispatcher for NullHost {}
