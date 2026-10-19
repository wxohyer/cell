//! Forward the complete narrow dispatcher contract through an App compatibility
//! wrapper. This macro contains no policy, execution state, or lifecycle loop.
#[macro_export]
macro_rules! delegate_host_dispatcher {
    ($wrapper:ty, $field:ident) => {
        const _: () = {
            use blueprint::*;
            use cell_runtime::*;
            impl cell_runtime::HostDispatcher for $wrapper {
                fn authorize_library_type_closure(
                    &self,
                    _run: RunId,
                    _candidate: &cell_runtime::LibraryTypeClosureCandidate,
                ) -> std::result::Result<(), LibraryCallError> {
                    cell_runtime::HostDispatcher::authorize_library_type_closure(
                        &self.$field,
                        _run,
                        _candidate,
                    )
                }
                fn debug_step_enter(
                    &mut self,
                    _scope: &InvocationScope,
                ) -> std::result::Result<(), String> {
                    cell_runtime::HostDispatcher::debug_step_enter(&mut self.$field, _scope)
                }
                fn debug_step_leave(&mut self, _scope: &InvocationScope) {
                    cell_runtime::HostDispatcher::debug_step_leave(&mut self.$field, _scope)
                }
                fn debug_install_identity(
                    &self,
                    _scope: &InvocationScope,
                    _call: &EffectCallId,
                ) -> std::result::Result<Option<DebugInstallIdentity>, String> {
                    cell_runtime::HostDispatcher::debug_install_identity(
                        &self.$field,
                        _scope,
                        _call,
                    )
                }
                fn publish_messages(
                    &mut self,
                    _scope: &InvocationScope,
                    _call: &EffectCallId,
                    _messages: Vec<RuntimeMessage>,
                ) -> std::result::Result<(), String> {
                    cell_runtime::HostDispatcher::publish_messages(
                        &mut self.$field,
                        _scope,
                        _call,
                        _messages,
                    )
                }
                fn task_lifetime(
                    &self,
                    _scope: &InvocationScope,
                    _operation: HostOperation,
                ) -> cell_runtime::HostTaskLifetime {
                    cell_runtime::HostDispatcher::task_lifetime(&self.$field, _scope, _operation)
                }
                fn cancel_task_with_disposition(
                    &mut self,
                    scope: &InvocationScope,
                    ticket: HostTaskHandle,
                    disposition: cell_runtime::CancelDisposition,
                ) {
                    cell_runtime::HostDispatcher::cancel_task_with_disposition(
                        &mut self.$field,
                        scope,
                        ticket,
                        disposition,
                    )
                }
                fn safe_point_required(&self) -> bool {
                    cell_runtime::HostDispatcher::safe_point_required(&self.$field)
                }
                fn authorize_library_call(
                    &self,
                    _scope: &InvocationScope,
                    binding: &CompiledLibraryCall,
                ) -> std::result::Result<(), LibraryCallError> {
                    cell_runtime::HostDispatcher::authorize_library_call(
                        &self.$field,
                        _scope,
                        binding,
                    )
                }
                fn authorize_library_observations(
                    &self,
                    _scope: &InvocationScope,
                    _call: &EffectCallId,
                    _binding: &CompiledLibraryCall,
                ) -> std::result::Result<(), LibraryCallError> {
                    cell_runtime::HostDispatcher::authorize_library_observations(
                        &self.$field,
                        _scope,
                        _call,
                        _binding,
                    )
                }
                fn publish_library_observation(
                    &mut self,
                    _scope: &InvocationScope,
                    _call: &EffectCallId,
                    _source: &SourceLocation,
                    _observation: cell_runtime::LibraryObservation,
                ) -> std::result::Result<(), LibraryCallError> {
                    cell_runtime::HostDispatcher::publish_library_observation(
                        &mut self.$field,
                        _scope,
                        _call,
                        _source,
                        _observation,
                    )
                }
                fn library_sync_number(
                    &mut self,
                    _scope: &InvocationScope,
                    _call: &EffectCallId,
                    _binding: &CompiledLibraryCall,
                    _input: f64,
                    _meter: blueprint::LibrarySyncMeter,
                ) -> std::result::Result<f64, LibraryCallError> {
                    cell_runtime::HostDispatcher::library_sync_number(
                        &mut self.$field,
                        _scope,
                        _call,
                        _binding,
                        _input,
                        _meter,
                    )
                }
                fn library_function(
                    &mut self,
                    _scope: &InvocationScope,
                    _call: &EffectCallId,
                    _binding: &CompiledLibraryCall,
                    _arguments: NamedValues,
                    _policy: LibraryHostPolicy,
                ) -> std::result::Result<NamedValues, LibraryCallError> {
                    cell_runtime::HostDispatcher::library_function(
                        &mut self.$field,
                        _scope,
                        _call,
                        _binding,
                        _arguments,
                        _policy,
                    )
                }
                fn library_bound_function(
                    &mut self,
                    _scope: &InvocationScope,
                    _call: &EffectCallId,
                    _binding: &CompiledLibraryCall,
                    _arguments: NamedValues,
                    _context: &cell_runtime::LibraryObjectContext<'_>,
                    _policy: LibraryHostPolicy,
                ) -> std::result::Result<NamedValues, LibraryCallError> {
                    cell_runtime::HostDispatcher::library_bound_function(
                        &mut self.$field,
                        _scope,
                        _call,
                        _binding,
                        _arguments,
                        _context,
                        _policy,
                    )
                }
                fn library_animator_task_operation(
                    &mut self,
                    _scope: &InvocationScope,
                    _call: &EffectCallId,
                    _binding: &CompiledLibraryCall,
                    _operation: cell_runtime::LibraryAnimatorTaskOperation,
                    _context: &cell_runtime::LibraryObjectContext<'_>,
                ) -> std::result::Result<f64, LibraryCallError> {
                    cell_runtime::HostDispatcher::library_animator_task_operation(
                        &mut self.$field,
                        _scope,
                        _call,
                        _binding,
                        _operation,
                        _context,
                    )
                }
                fn library_public_number_function(
                    &mut self,
                    _scope: &InvocationScope,
                    _call: &EffectCallId,
                    _binding: &CompiledLibraryCall,
                    _arguments: NamedValues,
                    _context: &cell_runtime::LibraryPublicNumberContext<'_>,
                ) -> std::result::Result<NamedValues, LibraryCallError> {
                    cell_runtime::HostDispatcher::library_public_number_function(
                        &mut self.$field,
                        _scope,
                        _call,
                        _binding,
                        _arguments,
                        _context,
                    )
                }
                fn begin_library_task(
                    &mut self,
                    _scope: &InvocationScope,
                    _call: &EffectCallId,
                    _binding: &CompiledLibraryCall,
                    _arguments: NamedValues,
                ) -> std::result::Result<HostTaskHandle, LibraryCallError> {
                    cell_runtime::HostDispatcher::begin_library_task(
                        &mut self.$field,
                        _scope,
                        _call,
                        _binding,
                        _arguments,
                    )
                }
                fn operation_spec(&self, _operation: HostOperation) -> Option<HostOperationSpec> {
                    cell_runtime::HostDispatcher::operation_spec(&self.$field, _operation)
                }
                fn prepare_owner(
                    &mut self,
                    _owner: OwnerHandle,
                    _kind: cell_runtime::OwnerKind,
                    _parent: Option<OwnerHandle>,
                ) -> std::result::Result<(), String> {
                    cell_runtime::HostDispatcher::prepare_owner(
                        &mut self.$field,
                        _owner,
                        _kind,
                        _parent,
                    )
                }
                fn mount_owner(&mut self, _owner: OwnerHandle) -> std::result::Result<(), String> {
                    cell_runtime::HostDispatcher::mount_owner(&mut self.$field, _owner)
                }
                fn retire_owner(&mut self, _owner: OwnerHandle) {
                    cell_runtime::HostDispatcher::retire_owner(&mut self.$field, _owner)
                }
                fn query(
                    &mut self,
                    _scope: &InvocationScope,
                    _call: &EffectCallId,
                    _operation: HostOperation,
                    _arguments: HostValues,
                ) -> std::result::Result<HostValues, String> {
                    cell_runtime::HostDispatcher::query(
                        &mut self.$field,
                        _scope,
                        _call,
                        _operation,
                        _arguments,
                    )
                }
                fn command(
                    &mut self,
                    _scope: &InvocationScope,
                    _call: &EffectCallId,
                    _operation: HostOperation,
                    _arguments: HostValues,
                ) -> std::result::Result<HostValues, String> {
                    cell_runtime::HostDispatcher::command(
                        &mut self.$field,
                        _scope,
                        _call,
                        _operation,
                        _arguments,
                    )
                }
                fn begin_task(
                    &mut self,
                    _scope: &InvocationScope,
                    _call: &EffectCallId,
                    _operation: HostOperation,
                    _arguments: HostValues,
                ) -> std::result::Result<HostTaskHandle, String> {
                    cell_runtime::HostDispatcher::begin_task(
                        &mut self.$field,
                        _scope,
                        _call,
                        _operation,
                        _arguments,
                    )
                }
                fn cancel_task(&mut self, _scope: &InvocationScope, _ticket: HostTaskHandle) {
                    cell_runtime::HostDispatcher::cancel_task(&mut self.$field, _scope, _ticket)
                }
            }
        };
    };
}
