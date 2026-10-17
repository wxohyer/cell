//! Public Number authority remains in the original Runtime endpoint lease.
use super::library_object_access::BoundLibraryKind;
use super::*;
use cell_blueprint_function::{BoundScalarQuery, NativeCallContext, NodeResult, ScalarValue};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PublicNumberAccess {
    Read,
    Write,
}
fn capability(binding: &CompiledLibraryCall) -> &'static str {
    if binding.spec().capabilities == [crate::builtin_function_libraries::ui_public_property::WRITE]
    {
        crate::builtin_function_libraries::ui_public_property::WRITE
    } else {
        crate::builtin_function_libraries::ui_public_property::READ
    }
}
struct PublicNumberAdapter<'a, 'proof> {
    context: &'a cell_runtime::LibraryPublicNumberContext<'proof>,
}
impl BoundScalarQuery for PublicNumberAdapter<'_, '_> {
    fn get_bound_value(&self) -> NodeResult<ScalarValue> {
        Ok(ScalarValue::Number(self.context.number()))
    }
    fn state_epoch(&self) -> u64 {
        self.context.state_epoch()
    }
    fn read_capability(&self) -> &str {
        crate::builtin_function_libraries::ui_public_property::READ
    }
}
impl ApplicationRuntimeHost {
    #[cfg(test)]
    pub(crate) fn external_number_request_queued(&self) -> bool {
        self.function_tasks.external_number_request_queued()
    }
    pub(super) fn authorize_external_public_number(
        &self,
        scope: &InvocationScope,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        cell_blueprint_function::public_number_host::task_spec(binding.spec())
            .map_err(crate::builtin_function_libraries::sdk_error)?;
        self.function_tasks.authorize(binding)?;
        self.object_access.authorize(
            BoundLibraryKind::UiPublicProperty,
            scope.run,
            capability(binding),
        )
    }
    #[cfg(test)]
    pub(crate) fn public_number_request_queued(&self) -> bool {
        self.function_tasks.public_number.request_queued()
    }

    pub(super) fn authorize_public_number(
        &self,
        scope: &InvocationScope,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        crate::builtin_function_libraries::ui_public_property::authorize(
            &self.input.library_catalog,
            binding,
        )?;
        self.object_access.authorize(
            BoundLibraryKind::UiPublicProperty,
            scope.run,
            capability(binding),
        )
    }
    pub(crate) fn public_number_snapshot(
        &self,
        run: RunId,
        state: RunState,
    ) -> Option<PublicNumberAccessSnapshot> {
        self.object_access.public_number_snapshot(run, state)
    }
    pub(crate) fn revoke_public_number(
        &mut self,
        run: RunId,
        expected: u64,
        access: PublicNumberAccess,
    ) -> Result<(), LibraryCallError> {
        self.object_access
            .revoke_public_number(run, expected, access == PublicNumberAccess::Write)
    }
    pub(super) fn invoke_public_number(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        arguments: NamedValues,
        context: &cell_runtime::LibraryPublicNumberContext<'_>,
    ) -> Result<NamedValues, LibraryCallError> {
        self.authorize_library_call(scope, binding)?;
        if context.scope() != *scope
            || context.call() != call
            || context.binding() != binding
            || context.endpoint_source().kind != ResourceKind::Ui
        {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "cell.library.public_number_proof",
                "public Number context differs from original Runtime call",
            ));
        }
        let grants = [capability(binding).to_owned()].into();
        let result = crate::builtin_function_libraries::ui_public_property::invoke(
            &self.input.library_catalog,
            binding,
            arguments,
            NativeCallContext::Query {
                host: &PublicNumberAdapter { context },
                capabilities: &grants,
            },
        );
        self.authorize_public_number(scope, binding)?;
        result
    }
    pub(super) fn drain_public_number_tasks(
        &mut self,
        session: &mut RunSession,
    ) -> Result<(), String> {
        let mut tasks = std::mem::take(&mut self.function_tasks.public_number);
        let before = tasks.len();
        let mut budget = std::mem::take(&mut self.builtin_advance);
        let result = tasks.drain(session, self, &mut budget);
        self.builtin_advance = budget;
        self.function_tasks
            .release_public_number_slots(before - tasks.len());
        self.function_tasks.public_number = tasks;
        result
    }
}
