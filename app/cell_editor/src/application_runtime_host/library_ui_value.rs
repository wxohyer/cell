//! Run-local policy and the short-lived adapter for Runtime-proved UI objects.
use super::*;
use cell_blueprint_function::{
    BoundScalarEffect, BoundScalarQuery, NativeCallContext, NodeError, NodeResult, ScalarValue,
};
use cell_runtime::LibraryObjectContext;
use std::cell::RefCell;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UiValueAccessSnapshot {
    pub run: RunId,
    pub generation: u64,
    pub enabled: bool,
}
#[derive(Default)]
pub(super) struct UiValueAccess {
    run: Option<RunId>,
    generation: u64,
    read: bool,
    write: bool,
    available: bool,
}
impl UiValueAccess {
    pub(super) fn for_input(input: &PreparedRunInput) -> Self {
        Self {
            available: input.programs.values().any(|program| {
                program
                    .required_library_calls
                    .iter()
                    .any(|call| call.spec().host_context.is_some())
            }),
            ..Default::default()
        }
    }
    // The application composition root explicitly approves this fixed release's
    // two distinct capabilities. No descriptor or external grant calls this.
    pub(super) fn bind_run(&mut self, run: RunId) -> Result<(), String> {
        match self.run {
            Some(current) if current != run => Err("对象函数授权属于另一运行".into()),
            Some(_) => Ok(()),
            None => {
                self.run = Some(run);
                self.generation = 1;
                self.read = true;
                self.write = true;
                Ok(())
            }
        }
    }
    fn authorize(&self, run: RunId, capability: &str) -> Result<(), LibraryCallError> {
        let allowed = match capability {
            crate::builtin_function_libraries::ui_value::READ => self.read,
            crate::builtin_function_libraries::ui_value::WRITE => self.write,
            _ => false,
        };
        if self.run != Some(run) || !allowed {
            return Err(revoked());
        }
        Ok(())
    }
    fn revoke(&mut self, run: RunId, expected: u64) -> Result<(), LibraryCallError> {
        if self.run != Some(run) || self.generation != expected || (!self.read && !self.write) {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "cell.library.ui_grant_stale",
                "the original UI object grant has retired",
            ));
        }
        // Fail closed even on generation exhaustion; this Run cannot re-enable.
        self.read = false;
        self.write = false;
        self.generation = self.generation.checked_add(1).ok_or_else(revoked)?;
        Ok(())
    }
    fn snapshot(&self, run: RunId, state: RunState) -> Option<UiValueAccessSnapshot> {
        (self.available && self.run == Some(run)).then_some(UiValueAccessSnapshot {
            run,
            generation: self.generation,
            enabled: (self.read || self.write)
                && matches!(state, RunState::Running | RunState::Paused),
        })
    }
}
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
    access: &'a UiValueAccess,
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
        self.map_fault(self.access.authorize(self.context.scope().run, capability))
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
        self.ui_value_access
            .authorize(scope.run, capability(binding)?)
    }
    pub(crate) fn ui_value_snapshot(
        &self,
        run: RunId,
        state: RunState,
    ) -> Option<UiValueAccessSnapshot> {
        self.ui_value_access.snapshot(run, state)
    }
    pub(crate) fn revoke_ui_value(
        &mut self,
        run: RunId,
        expected: u64,
    ) -> Result<(), LibraryCallError> {
        self.ui_value_access.revoke(run, expected)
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
            access: &self.ui_value_access,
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
        self.ui_value_access
            .authorize(scope.run, capability(binding)?)?;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn read_permission_never_grants_write_and_old_revoke_cannot_retarget_a_new_run() {
        let mut ids = SequenceIdGenerator::new(94_120_000);
        let a = ids.generate();
        let b = ids.generate();
        let mut grant = UiValueAccess::default();
        assert!(
            grant
                .authorize(a, crate::builtin_function_libraries::ui_value::READ)
                .is_err()
        );
        grant.bind_run(a).unwrap();
        grant.write = false;
        assert!(
            grant
                .authorize(a, crate::builtin_function_libraries::ui_value::READ)
                .is_ok()
        );
        assert!(
            grant
                .authorize(a, crate::builtin_function_libraries::ui_value::WRITE)
                .is_err()
        );
        assert!(grant.bind_run(b).is_err());
        assert!(grant.revoke(b, 1).is_err());
        grant.revoke(a, 1).unwrap();
        assert_eq!(grant.generation, 2);
        assert!(grant.revoke(a, 1).is_err());
        assert!(
            grant
                .authorize(a, crate::builtin_function_libraries::ui_value::READ)
                .is_err()
        );
        grant.bind_run(a).unwrap();
        assert!(!grant.read && !grant.write);

        // Even an exhausted generation closes access. The App can distinguish
        // this actual revocation from an unchanged stale-generation rejection.
        grant.available = true;
        grant.generation = u64::MAX;
        grant.read = true;
        grant.write = true;
        let before = grant.snapshot(a, RunState::Running).unwrap();
        assert!(grant.revoke(a, u64::MAX).is_err());
        let after = grant.snapshot(a, RunState::Running).unwrap();
        assert_ne!(before, after);
        assert!(!after.enabled);
        assert!(
            grant
                .authorize(a, crate::builtin_function_libraries::ui_value::READ)
                .is_err()
        );
        assert!(
            grant
                .authorize(a, crate::builtin_function_libraries::ui_value::WRITE)
                .is_err()
        );
    }
}
