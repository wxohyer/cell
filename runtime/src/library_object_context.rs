//! One synchronous, non-transferable view of an actual instance's bound object.
use crate::*;
use blueprint::*;
use blueprint_definition::{
    BindingId,
    function_library::{HostContextObjectKind, HostContextSpec},
};

/// Constructed only by Runtime's original library dispatch. It borrows the live
/// registry/plan for this callback and has no Clone, serde or public constructor.
pub struct LibraryObjectContext<'call> {
    scope: InvocationScope,
    call: &'call EffectCallId,
    binding: &'call CompiledLibraryCall,
    binding_id: BindingId,
    object: &'call crate::session::ObjectRecord,
    plan: &'call InstanceBindingPlan,
    epoch: u64,
}
impl std::fmt::Debug for LibraryObjectContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryObjectContext")
            .field("scope", &self.scope)
            .field("binding_id", &self.binding_id)
            .field("object", &self.object.handle)
            .finish_non_exhaustive()
    }
}
impl LibraryObjectContext<'_> {
    pub fn scope(&self) -> InvocationScope {
        self.scope
    }
    pub fn call(&self) -> &EffectCallId {
        self.call
    }
    pub fn binding(&self) -> &CompiledLibraryCall {
        self.binding
    }
    pub fn binding_id(&self) -> BindingId {
        self.binding_id
    }
    pub fn object(&self) -> RuntimeObjectHandle {
        self.object.handle
    }
    pub fn source(&self) -> OwnerLocalSource {
        self.object
            .binding_source
            .expect("validated bound object source")
    }
    pub fn binding_owner(&self) -> BindingOwner {
        self.plan.binding_owner
    }
    pub fn endpoint_source(&self) -> FrozenResourceRef {
        self.plan.endpoint_source
    }
    pub fn definition_source(&self) -> DefinitionSourceKey {
        self.plan.definition_source
    }
    pub fn state_epoch(&self) -> u64 {
        self.epoch
    }
}
fn protocol(message: &'static str) -> LibraryCallError {
    LibraryCallError::new(
        LibraryCallErrorKind::Protocol,
        "cell.library.object_context",
        message,
    )
}
pub(crate) fn context_budget() -> LibraryCallError {
    LibraryCallError::new(
        LibraryCallErrorKind::Budget,
        "cell.library.context_epoch",
        "library context epoch exhausted",
    )
}
impl RunSession {
    pub(crate) fn library_object_context<'call>(
        &'call self,
        scope: &InvocationScope,
        call: &'call EffectCallId,
        binding: &'call CompiledLibraryCall,
    ) -> Result<LibraryObjectContext<'call>, LibraryCallError> {
        let active = self
            .scheduler
            .tasks
            .get(&scope.task)
            .is_some_and(|task| task.scope == *scope)
            || self
                .inflight_allocation
                .is_some_and(|(current, _)| current == *scope);
        if !active
            || self.cleanup_owner.is_some()
            || call.invocation != scope.invocation
            || scope.run != self.run
            || !(self.state == RunState::Running
                || self.state == RunState::Paused && self.debug.stepping == Some(*scope))
        {
            return Err(protocol(
                "bound object requires the actual active synchronous scope",
            ));
        }
        scope
            .validate()
            .map_err(|_| protocol("bound object scope is malformed"))?;
        let owner = self
            .owners
            .get(self.run, scope.owner)
            .map_err(|_| protocol("bound object Owner is stale"))?;
        let (owner_kind, endpoint_kind, object_kind) = match binding.spec().host_context {
            Some(HostContextSpec::BoundObject {
                object_kind: HostContextObjectKind::UiWidget,
            }) => (OwnerKind::Ui, ResourceKind::Ui, ObjectKind::UiWidget),
            Some(HostContextSpec::BoundObject {
                object_kind: HostContextObjectKind::Animator,
            }) => (OwnerKind::Scene, ResourceKind::Scene, ObjectKind::Animator),
            Some(HostContextSpec::UiPublicPropertyNumber) | None => {
                return Err(protocol(
                    "bound object context is missing or belongs to a public endpoint",
                ));
            }
        };
        // First Animator slice is Scene-only. A Prefab can contain Animator
        // bindings, but neither its Owner nor its endpoint is admitted here.
        if owner.state != OwnerState::Ready || owner.kind != owner_kind {
            return Err(protocol("bound object requires its exact Ready host Owner"));
        }
        let instance = self
            .instance(scope.instance)
            .map_err(|_| protocol("bound object instance is stale"))?;
        if !instance
            .program
            .required_library_calls
            .iter()
            .any(|frozen| frozen.as_ref() == binding)
        {
            return Err(protocol(
                "bound object differs from the frozen library call",
            ));
        }
        let id = binding
            .context_target()
            .ok_or_else(|| protocol("bound object target is missing"))?;
        if instance.program.required_bindings.get(&id)
            != Some(&CompiledBindingRequirement::Local { object_kind })
        {
            return Err(protocol(
                "bound object requirement differs from the exact local context kind",
            ));
        }
        let plan = instance
            .binding_plan
            .as_ref()
            .ok_or_else(|| protocol("bound object requires the actual instance binding plan"))?;
        let Some(ResolvedBinding::Local(source)) = plan.bindings.get(&id) else {
            return Err(protocol("bound object binding is not local"));
        };
        if source.owner != plan.binding_owner
            || source.kind != object_kind
            || plan.endpoint_source.kind != endpoint_kind
            || plan.binding_owner.project != plan.endpoint_source.project
            || plan.binding_owner.asset != plan.endpoint_source.resource
            || instance.source_resource != Some(plan.endpoint_source)
            || instance.program.definition_source != Some(plan.definition_source)
            || instance.program.owner.project != plan.definition_source.resource.project
            || instance.program.owner.resource != plan.definition_source.resource.resource
            || instance.program.owner.definition != plan.definition_source.definition
        {
            return Err(protocol("bound object plan source or binding slot differs"));
        }
        self.validate_resource(plan.endpoint_source)
            .map_err(|_| protocol("bound object endpoint is not frozen"))?;
        self.validate_resource(plan.definition_source.resource)
            .map_err(|_| protocol("bound object code source is not frozen"))?;
        let value = instance
            .bindings
            .get(&id)
            .ok_or_else(|| protocol("bound object has not been resolved"))?;
        self.validate_value_for_instance(scope.instance, value)
            .map_err(|_| protocol("bound object value is not current"))?;
        self.validate_private_targets(scope, value)
            .map_err(|_| protocol("bound object is a private foreign target"))?;
        let Value::Handle(RuntimeHandle::Object(handle)) = value else {
            return Err(protocol("bound object is not an object capability"));
        };
        self.validate_handle(RuntimeHandle::Object(*handle))
            .map_err(|_| protocol("bound object handle is stale"))?;
        if handle.owner != scope.owner || handle.kind != object_kind {
            return Err(protocol("bound object owner or kind differs"));
        }
        let object = self
            .objects
            .get(&handle.object)
            .filter(|record| record.handle == *handle && record.binding_source == Some(*source))
            .ok_or_else(|| protocol("bound object source differs from the registry"))?;
        let epoch = self
            .checked_host_epoch(scope.instance)
            .map_err(|_| context_budget())?;
        Ok(LibraryObjectContext {
            scope: *scope,
            call,
            binding,
            binding_id: id,
            object,
            plan,
            epoch,
        })
    }
    // Keep all public query/state mutators within the same representable stamp
    // space; otherwise a saturating Host sum could hide a later change.
    pub(crate) fn next_query_epoch(&self) -> RuntimeResult<u64> {
        let next = self.query_epoch.checked_add(1).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Budget, "runtime query epoch exhausted")
        })?;
        if self
            .instances
            .values()
            .any(|record| next.checked_add(record.state_epoch).is_none())
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "combined Host epoch exhausted",
            ));
        }
        Ok(next)
    }
    // Animator models can be shared by several behavior instances. Reserve both
    // the existing caller-state increment and global invalidation atomically,
    // including their combined stamp before entering any Host effect.
    pub(crate) fn next_shared_host_epochs(
        &self,
        instance: InstanceHandle,
    ) -> RuntimeResult<(u64, u64)> {
        let state = self.next_host_epoch(instance)?;
        let query = self.next_query_epoch()?;
        query.checked_add(state).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Budget, "combined Host epoch exhausted")
        })?;
        Ok((state, query))
    }
    pub(crate) fn checked_host_epoch(&self, instance: InstanceHandle) -> RuntimeResult<u64> {
        self.query_epoch
            .checked_add(self.instance(instance)?.state_epoch)
            .ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::Budget, "combined Host epoch exhausted")
            })
    }
    pub(crate) fn next_host_epoch(&self, instance: InstanceHandle) -> RuntimeResult<u64> {
        let next = self
            .instance(instance)?
            .state_epoch
            .checked_add(1)
            .ok_or_else(|| {
                RuntimeError::new(RuntimeErrorKind::Budget, "Host state epoch exhausted")
            })?;
        self.query_epoch.checked_add(next).ok_or_else(|| {
            RuntimeError::new(RuntimeErrorKind::Budget, "combined Host epoch exhausted")
        })?;
        Ok(next)
    }
}
