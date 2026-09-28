use blueprint::*;
/// Platform adapters have no author-write API. Static mounting happens before Ready.
pub trait HostDispatcher {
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
