//! Run-local policy and the short-lived adapter for Runtime-proved UI objects.
use super::*;
use cell_blueprint_function::{
    BoundScalarEffect, BoundScalarQuery, NativeCallContext, NodeError, NodeResult, ScalarValue,
};
use cell_runtime::LibraryObjectContext;
use std::cell::RefCell;
use std::collections::BTreeSet;

use super::library_object_access::{BoundLibraryKind, ObjectLibraryAccess};

fn revoked() -> LibraryCallError {
    LibraryCallError::new(
        LibraryCallErrorKind::Permission,
        "cell.builtin.ui_value_revoked",
        "UI object function capability was revoked for this Run",
    )
}
fn capability(binding: &CompiledLibraryCall) -> Result<&'static str, LibraryCallError> {
    match binding.spec().id.as_str() {
        "read_number" => Ok(crate::builtin_function_libraries::ui_value::READ),
        "write_number" => Ok(crate::builtin_function_libraries::ui_value::WRITE),
        _ => Err(revoked()),
    }
}

struct UiNumberAdapter<'a, 'proof> {
    ui: &'a mut RuntimeUiHost,
    access: &'a ObjectLibraryAccess,
    context: &'a LibraryObjectContext<'proof>,
    first_fault: RefCell<Option<LibraryCallError>>,
}
impl UiNumberAdapter<'_, '_> {
    fn map_fault<T>(&self, value: Result<T, LibraryCallError>) -> NodeResult<T> {
        value.map_err(|error| {
            let mut first = self.first_fault.borrow_mut();
            if first.is_none() {
                *first = Some(error);
            }
            NodeError::context_unavailable("current bound UI operation was rejected")
        })
    }
    fn allowed(&self, capability: &str) -> NodeResult<()> {
        if self.first_fault.borrow().is_some() {
            return Err(NodeError::context_unavailable(
                "previous bound UI operation failed",
            ));
        }
        self.map_fault(self.access.authorize(
            BoundLibraryKind::UiValue,
            self.context.scope().run,
            capability,
        ))
    }
}
impl BoundScalarQuery for UiNumberAdapter<'_, '_> {
    fn get_bound_value(&self) -> NodeResult<ScalarValue> {
        self.allowed(crate::builtin_function_libraries::ui_value::READ)?;
        self.map_fault(self.ui.library_number_get(self.context))
            .map(ScalarValue::Number)
    }
    fn state_epoch(&self) -> u64 {
        self.context.state_epoch()
    }
    fn read_capability(&self) -> &str {
        crate::builtin_function_libraries::ui_value::READ
    }
}
impl BoundScalarEffect for UiNumberAdapter<'_, '_> {
    fn set_bound_value(&mut self, value: ScalarValue) -> NodeResult<()> {
        self.allowed(crate::builtin_function_libraries::ui_value::WRITE)?;
        let ScalarValue::Number(value) = value else {
            return self.map_fault(Err(LibraryCallError::new(
                LibraryCallErrorKind::Input,
                "cell.library.ui_number",
                "UI number context accepts only finite Number",
            )));
        };
        let result = self.ui.library_number_set(self.context, value);
        self.map_fault(result)
    }
    fn write_capability(&self) -> &str {
        crate::builtin_function_libraries::ui_value::WRITE
    }
}

impl ApplicationRuntimeHost {
    pub(super) fn authorize_ui_value(
        &self,
        scope: &InvocationScope,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        crate::builtin_function_libraries::ui_value::authorize(
            &self.input.library_catalog,
            binding,
        )?;
        self.object_access
            .authorize(BoundLibraryKind::UiValue, scope.run, capability(binding)?)
    }
    pub(crate) fn ui_value_snapshot(
        &self,
        run: RunId,
        state: RunState,
    ) -> Option<UiValueAccessSnapshot> {
        self.object_access.ui_snapshot(run, state)
    }
    pub(crate) fn revoke_ui_value(
        &mut self,
        run: RunId,
        expected: u64,
    ) -> Result<(), LibraryCallError> {
        self.object_access.revoke_ui(run, expected)
    }
    pub(super) fn invoke_ui_value(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        arguments: NamedValues,
        context: &LibraryObjectContext<'_>,
    ) -> Result<NamedValues, LibraryCallError> {
        self.authorize_library_call(scope, binding)?;
        if context.scope() != *scope
            || context.call() != call
            || context.binding() != binding
            || binding.context_target() != Some(context.binding_id())
        {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "cell.library.ui_proof",
                "bound function context differs from the original call",
            ));
        }
        self.authorize_ui_value(scope, binding)?;
        let grants: BTreeSet<String> = [capability(binding)?.to_owned()].into();
        // Split the actual fields; the adapter never owns or copies RunSession.
        let mut adapter = UiNumberAdapter {
            ui: &mut self.ui,
            access: &self.object_access,
            context,
            first_fault: RefCell::new(None),
        };
        let result = match binding.spec().effect {
            cell_blueprint_function::CallableEffect::Query => {
                crate::builtin_function_libraries::ui_value::invoke(
                    &self.input.library_catalog,
                    binding,
                    arguments,
                    NativeCallContext::Query {
                        host: &adapter,
                        capabilities: &grants,
                    },
                )
            }
            cell_blueprint_function::CallableEffect::Write => {
                crate::builtin_function_libraries::ui_value::invoke(
                    &self.input.library_catalog,
                    binding,
                    arguments,
                    NativeCallContext::Effect {
                        host: &mut adapter,
                        capabilities: &grants,
                    },
                )
            }
            _ => return Err(revoked()),
        };
        let fault = adapter.first_fault.into_inner();
        if let Some(fault) = fault {
            return Err(fault);
        }
        self.object_access
            .authorize(BoundLibraryKind::UiValue, scope.run, capability(binding)?)?;
        result
    }
}
