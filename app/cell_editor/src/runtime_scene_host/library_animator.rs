//! Scene-only numeric Animator access from Runtime's original borrowed proof.
use super::*;
use cell_runtime::LibraryObjectContext;
use scene_editor_frontend::runtime_overrides::RuntimeAnimatorSeekError;

fn failure(kind: LibraryCallErrorKind, code: &str, message: &str) -> LibraryCallError {
    LibraryCallError::new(kind, code, message)
}
fn host_error(error: RuntimeSceneHostError) -> LibraryCallError {
    let (kind, code, message) = match error {
        RuntimeSceneHostError::Budget => (
            LibraryCallErrorKind::Budget,
            "cell.library.animator.budget",
            "Scene runtime budget is exhausted",
        ),
        RuntimeSceneHostError::InvalidHandle => (
            LibraryCallErrorKind::Permission,
            "cell.library.animator.source",
            "Animator differs from the live bound Scene source",
        ),
        RuntimeSceneHostError::NotReady => (
            LibraryCallErrorKind::Unavailable,
            "cell.library.animator.not_ready",
            "Animator Scene is not mounted or has no playable clip",
        ),
        RuntimeSceneHostError::Paused => (
            LibraryCallErrorKind::Permission,
            "cell.library.animator.paused",
            "Animator access requires the active execution scope",
        ),
        RuntimeSceneHostError::InvalidValue => (
            LibraryCallErrorKind::Input,
            "cell.library.animator.seconds",
            "Animator seconds must be finite and inside the selected clip",
        ),
        _ => (
            LibraryCallErrorKind::Protocol,
            "cell.library.animator.driver",
            "Scene runtime rejected Animator sampling",
        ),
    };
    failure(kind, code, message)
}
fn seek_error(error: RuntimeAnimatorSeekError) -> LibraryCallError {
    match error {
        RuntimeAnimatorSeekError::Unavailable => host_error(RuntimeSceneHostError::NotReady),
        RuntimeAnimatorSeekError::Asset(cell_3d::asset::AssetError::Budget)
        | RuntimeAnimatorSeekError::SampleEpoch => host_error(RuntimeSceneHostError::Budget),
        RuntimeAnimatorSeekError::Asset(cell_3d::asset::AssetError::Invalid(_)) => {
            let mut error = host_error(RuntimeSceneHostError::InvalidValue);
            error.field = Some("seconds".into());
            error
        }
        RuntimeAnimatorSeekError::Asset(_) | RuntimeAnimatorSeekError::Sampling(_) => {
            // Never classify by Display text, including user-controlled diagnostics.
            host_error(RuntimeSceneHostError::Unsupported)
        }
    }
}

impl RuntimeSceneHost {
    fn library_animator_target(
        &self,
        context: &LibraryObjectContext<'_>,
    ) -> std::result::Result<(OwnerHandle, ProjectedComponentId), LibraryCallError> {
        let scope = context.scope();
        self.caller(&scope).map_err(host_error)?;
        if self.library_closing {
            return Err(failure(
                LibraryCallErrorKind::Permission,
                "cell.library.animator.closing",
                "Animator access is unavailable while closing",
            ));
        }
        if self.paused && self.debug_scope != Some(scope) {
            return Err(host_error(RuntimeSceneHostError::Paused));
        }
        let invalid = || host_error(RuntimeSceneHostError::InvalidHandle);
        let record = self.records.get(&scope.owner).ok_or_else(invalid)?;
        if !record.mounted {
            return Err(host_error(RuntimeSceneHostError::NotReady));
        }
        let plan = self
            .input
            .binding_plans
            .get(&record.key)
            .ok_or_else(invalid)?;
        let source = context.source();
        let object = context.object();
        if !self
            .owners
            .get(&scope.owner)
            .is_some_and(|owner| owner.kind == OwnerKind::Scene)
            || record.instance != Some(scope.instance)
            || record.model_owner != scope.owner
            || record.prefix.is_some()
            || record.prepared.key != record.key
            || object.owner != scope.owner
            || object.kind != ObjectKind::Animator
            || source.kind != ObjectKind::Animator
            || source.owner != context.binding_owner()
            || plan.binding_owner != context.binding_owner()
            || plan.endpoint_source.kind != blueprint::ResourceKind::Scene
            || plan.endpoint_source != context.endpoint_source()
            || plan.definition_source != context.definition_source()
            || context.binding().context_target() != Some(context.binding_id())
            || plan.bindings.get(&context.binding_id()) != Some(&ResolvedBinding::Local(source))
            || record.source
                != (SourceOwner {
                    project: source.owner.project,
                    resource: source.owner.asset,
                    definition: plan.definition_source.definition,
                })
            || context.call().invocation != scope.invocation
            || frozen_reference(&self.input.frozen, record.key.asset, record.key.pinned).ok()
                != Some(context.endpoint_source())
            || !self
                .input
                .frozen
                .assets
                .get(&record.key)
                .is_some_and(|asset| asset.kind == db::AssetKind::Scene)
            || record
                .prepared
                .source
                .scene
                .attachment
                .as_ref()
                .map(|attachment| attachment.slot_id)
                != Some(source.owner.slot)
        {
            return Err(invalid());
        }
        let local = LocalSource {
            owner: record.source,
            kind: ObjectKind::Animator,
            object: source.object,
        };
        let target = record.targets.get(&local).ok_or_else(invalid)?;
        let (model_owner, mapped) = self
            .object_target(
                &scope,
                &Value::Handle(RuntimeHandle::Object(object)),
                ObjectKind::Animator,
            )
            .map_err(host_error)?;
        if model_owner != record.model_owner || mapped != *target {
            return Err(invalid());
        }
        let Target::Animator(ProjectedComponentId::Author(component)) = mapped else {
            // Prefab-projected IDs stay a separate endpoint/Owner category.
            return Err(invalid());
        };
        if component.into_raw() != source.object
            || !record
                .prepared
                .source
                .scene
                .components
                .get(&component)
                .is_some_and(|component| {
                    matches!(component.kind, SceneComponentKind::Animator { .. })
                })
        {
            return Err(invalid());
        }
        let state = self.state(model_owner).map_err(host_error)?;
        let actual_source = state.source();
        if !Arc::ptr_eq(actual_source, &record.prepared.source)
            || actual_source.project != record.prepared.source.project
            || actual_source.project_revision != record.prepared.source.project_revision
            || actual_source.scene_asset != record.key.asset
            || actual_source.author_revision != record.prepared.source.author_revision
        {
            return Err(invalid());
        }
        let id = ProjectedComponentId::Author(component);
        state
            .animator(id)
            .ok_or_else(|| host_error(RuntimeSceneHostError::NotReady))?;
        Ok((model_owner, id))
    }
    pub(crate) fn library_animator_get_seconds(
        &self,
        context: &LibraryObjectContext<'_>,
    ) -> std::result::Result<f64, LibraryCallError> {
        let (owner, id) = self.library_animator_target(context)?;
        let value = self
            .state(owner)
            .map_err(host_error)?
            .animator(id)
            .ok_or_else(|| host_error(RuntimeSceneHostError::NotReady))?
            .sample()
            .seconds;
        if !value.is_finite() {
            return Err(failure(
                LibraryCallErrorKind::Output,
                "cell.library.animator.output",
                "Animator produced non-finite clip seconds",
            ));
        }
        Ok(value)
    }
    pub(crate) fn library_animator_set_seconds(
        &mut self,
        context: &LibraryObjectContext<'_>,
        seconds: f64,
    ) -> std::result::Result<(), LibraryCallError> {
        let (owner, id) = self.library_animator_target(context)?;
        self.mutate_state_with_error(
            owner,
            |state| state.animator_seek_checked(id, seconds).map_err(seek_error),
            host_error,
        )
    }
}

#[cfg(test)]
mod tests;
