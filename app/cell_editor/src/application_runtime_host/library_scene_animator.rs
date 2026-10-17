//! Run-local policy and the short-lived adapter for Runtime-proved Scene Animator objects.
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
        "cell.builtin.scene_animator_revoked",
        "Animator object function capability was revoked for this Run",
    )
}
fn capability(binding: &CompiledLibraryCall) -> Result<&'static str, LibraryCallError> {
    match binding.spec().id.as_str() {
        "read_seconds" => Ok(crate::builtin_function_libraries::scene_animator::READ),
        "seek_seconds" => Ok(crate::builtin_function_libraries::scene_animator::WRITE),
        _ => Err(revoked()),
    }
}

struct AnimatorAdapter<'a, 'proof> {
    scene: &'a mut RuntimeSceneHost,
    access: &'a ObjectLibraryAccess,
    context: &'a LibraryObjectContext<'proof>,
    first_fault: RefCell<Option<LibraryCallError>>,
}
impl AnimatorAdapter<'_, '_> {
    fn map_fault<T>(&self, value: Result<T, LibraryCallError>) -> NodeResult<T> {
        value.map_err(|error| {
            let mut first = self.first_fault.borrow_mut();
            if first.is_none() {
                *first = Some(error);
            }
            NodeError::context_unavailable("current bound Animator operation was rejected")
        })
    }
    fn allowed(&self, capability: &str) -> NodeResult<()> {
        if self.first_fault.borrow().is_some() {
            return Err(NodeError::context_unavailable(
                "previous bound Animator operation failed",
            ));
        }
        self.map_fault(self.access.authorize(
            BoundLibraryKind::SceneAnimator,
            self.context.scope().run,
            capability,
        ))
    }
}
impl BoundScalarQuery for AnimatorAdapter<'_, '_> {
    fn get_bound_value(&self) -> NodeResult<ScalarValue> {
        self.allowed(crate::builtin_function_libraries::scene_animator::READ)?;
        self.map_fault(self.scene.library_animator_get_seconds(self.context))
            .map(ScalarValue::Number)
    }
    fn state_epoch(&self) -> u64 {
        self.context.state_epoch()
    }
    fn read_capability(&self) -> &str {
        crate::builtin_function_libraries::scene_animator::READ
    }
}
impl BoundScalarEffect for AnimatorAdapter<'_, '_> {
    fn set_bound_value(&mut self, value: ScalarValue) -> NodeResult<()> {
        self.allowed(crate::builtin_function_libraries::scene_animator::WRITE)?;
        let ScalarValue::Number(value) = value else {
            return self.map_fault(Err(LibraryCallError::new(
                LibraryCallErrorKind::Input,
                "cell.library.animator_seconds",
                "Animator seconds context accepts only finite Number",
            )));
        };
        let result = self.scene.library_animator_set_seconds(self.context, value);
        self.map_fault(result)
    }
    fn write_capability(&self) -> &str {
        crate::builtin_function_libraries::scene_animator::WRITE
    }
}

impl ApplicationRuntimeHost {
    pub(super) fn authorize_external_animator(
        &self,
        scope: &InvocationScope,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        cell_blueprint_function::animator_host::task_spec(binding.spec())
            .map_err(crate::builtin_function_libraries::sdk_error)?;
        self.function_tasks.authorize(binding)?;
        if self.owners.get(&scope.owner).map(|o| o.0) != Some(OwnerKind::Scene) {
            return Err(revoked());
        }
        self.object_access.authorize(
            BoundLibraryKind::SceneAnimator,
            scope.run,
            &binding.spec().capabilities[0],
        )
    }
    pub(super) fn invoke_external_animator(
        &mut self,
        scope: &InvocationScope,
        call: &EffectCallId,
        binding: &CompiledLibraryCall,
        operation: cell_runtime::LibraryAnimatorTaskOperation,
        context: &LibraryObjectContext<'_>,
    ) -> Result<f64, LibraryCallError> {
        self.authorize_external_animator(scope, binding)?;
        if context.scope() != *scope
            || context.call() != call
            || context.binding() != binding
            || binding.context_target() != Some(context.binding_id())
            || context.endpoint_source().kind != ResourceKind::Scene
        {
            return Err(revoked());
        }
        let value = match operation {
            cell_runtime::LibraryAnimatorTaskOperation::ReadSeconds => {
                self.object_access.authorize(
                    BoundLibraryKind::SceneAnimator,
                    scope.run,
                    crate::builtin_function_libraries::scene_animator::READ,
                )?;
                self.scene_host.library_animator_get_seconds(context)
            }
            cell_runtime::LibraryAnimatorTaskOperation::SeekSeconds(value) => {
                self.object_access.authorize(
                    BoundLibraryKind::SceneAnimator,
                    scope.run,
                    crate::builtin_function_libraries::scene_animator::WRITE,
                )?;
                self.scene_host
                    .library_animator_set_seconds(context, value)
                    .map(|_| 0.0)
            }
        };
        self.authorize_external_animator(scope, binding)?;
        value
    }

    pub(super) fn authorize_scene_animator(
        &self,
        scope: &InvocationScope,
        binding: &CompiledLibraryCall,
    ) -> Result<(), LibraryCallError> {
        crate::builtin_function_libraries::scene_animator::authorize(
            &self.input.library_catalog,
            binding,
        )?;
        if self.owners.get(&scope.owner).map(|owner| owner.0) != Some(OwnerKind::Scene) {
            return Err(revoked());
        }
        self.object_access.authorize(
            BoundLibraryKind::SceneAnimator,
            scope.run,
            capability(binding)?,
        )
    }
    pub(crate) fn scene_animator_snapshot(
        &self,
        run: RunId,
        state: RunState,
    ) -> Option<SceneAnimatorAccessSnapshot> {
        self.object_access.animator_snapshot(run, state)
    }
    pub(crate) fn revoke_scene_animator(
        &mut self,
        run: RunId,
        expected: u64,
        access: SceneAnimatorAccess,
    ) -> Result<(), LibraryCallError> {
        self.object_access.revoke_animator(run, expected, access)
    }
    pub(super) fn invoke_scene_animator(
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
            || context.endpoint_source().kind != ResourceKind::Scene
        {
            return Err(LibraryCallError::new(
                LibraryCallErrorKind::Permission,
                "cell.library.animator_proof",
                "bound function context differs from the original call",
            ));
        }
        self.authorize_scene_animator(scope, binding)?;
        let grants: BTreeSet<String> = [capability(binding)?.to_owned()].into();
        // Split the actual fields; the adapter never owns or copies RunSession.
        let mut adapter = AnimatorAdapter {
            scene: &mut self.scene_host,
            access: &self.object_access,
            context,
            first_fault: RefCell::new(None),
        };
        let result = match binding.spec().effect {
            cell_blueprint_function::CallableEffect::Query => {
                crate::builtin_function_libraries::scene_animator::invoke(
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
                crate::builtin_function_libraries::scene_animator::invoke(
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
        self.object_access.authorize(
            BoundLibraryKind::SceneAnimator,
            scope.run,
            capability(binding)?,
        )?;
        result
    }
}
