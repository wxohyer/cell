use blueprint::*;
/// Platform adapters have no author-write API. Static mounting happens before Ready.
pub trait HostDispatcher {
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
