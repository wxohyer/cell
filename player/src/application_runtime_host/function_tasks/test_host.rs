use super::*;
use cell_runtime::HostDispatcher;
pub(super) struct Host {
    pub(super) tasks: FunctionTaskHost,
    pub(super) calls: usize,
}
impl HostDispatcher for Host {
    fn authorize_library_call(
        &self,
        _: &InvocationScope,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        self.tasks.authorize(binding)
    }
    fn begin_library_task(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        args: NamedValues,
    ) -> Result<HostTaskHandle, LibraryCallError> {
        self.calls += 1;
        self.tasks.begin(scope, call, binding, args)
    }
    fn cancel_task(&mut self, scope: &InvocationScope, ticket: HostTaskHandle) {
        self.tasks
            .cancel(scope, ticket, CancelDisposition::CancelWork);
    }
    fn retire_owner(&mut self, owner: OwnerHandle) {
        self.tasks.retire_owner(owner);
    }
}
