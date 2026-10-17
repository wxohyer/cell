//! Run-local grants share one identity; none of these projections owns a Run.
use super::*;
use cell_blueprint_function::{HostContextObjectKind, HostContextSpec};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BoundLibraryKind {
    UiValue,
    SceneAnimator,
    UiPublicProperty,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SceneAnimatorAccess {
    Read,
    Seek,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct UiValueAccessSnapshot {
    pub run: RunId,
    pub generation: u64,
    pub enabled: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SceneAnimatorAccessSnapshot {
    pub run: RunId,
    pub generation: u64,
    pub read_enabled: bool,
    pub seek_enabled: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PublicNumberAccessSnapshot {
    pub run: RunId,
    pub generation: u64,
    pub read_enabled: bool,
    pub write_enabled: bool,
}
#[derive(Default)]
struct Grant {
    generation: u64,
    available: bool,
    read: bool,
    write: bool,
}
#[derive(Default)]
pub(super) struct ObjectLibraryAccess {
    run: Option<RunId>,
    ui: Grant,
    animator: Grant,
    public_number: Grant,
}
impl BoundLibraryKind {
    fn capability(self, write: bool) -> &'static str {
        match (self, write) {
            (Self::UiValue, false) => crate::builtin_function_libraries::ui_value::READ,
            (Self::UiValue, true) => crate::builtin_function_libraries::ui_value::WRITE,
            (Self::UiPublicProperty, false) => {
                crate::builtin_function_libraries::ui_public_property::READ
            }
            (Self::UiPublicProperty, true) => {
                crate::builtin_function_libraries::ui_public_property::WRITE
            }
            (Self::SceneAnimator, false) => crate::builtin_function_libraries::scene_animator::READ,
            (Self::SceneAnimator, true) => crate::builtin_function_libraries::scene_animator::WRITE,
        }
    }
    fn denied(self) -> LibraryCallError {
        LibraryCallError::new(
            LibraryCallErrorKind::Permission,
            match self {
                Self::UiValue => "cell.builtin.ui_value_revoked",
                Self::UiPublicProperty => "cell.builtin.ui_public_property_revoked",
                Self::SceneAnimator => "cell.builtin.scene_animator_revoked",
            },
            "the exact object function capability was revoked for this Run",
        )
    }
    pub(super) fn for_call(input: &PreparedRunInput, call: &CompiledLibraryCall) -> Option<Self> {
        match call.spec().host_context {
            Some(HostContextSpec::BoundObject {
                object_kind: HostContextObjectKind::UiWidget,
            }) if crate::builtin_function_libraries::ui_value::authorize(
                &input.library_catalog,
                call,
            )
            .is_ok() =>
            {
                Some(Self::UiValue)
            }
            Some(HostContextSpec::BoundObject {
                object_kind: HostContextObjectKind::Animator,
            }) if (matches!(&call.reference().implementation,cell_blueprint_function::ImplementationRef::Wasm{profile,..} if profile==cell_blueprint_function::ANIMATOR_TASK_WASM_PROFILE)
                && cell_blueprint_function::animator_host::task_spec(call.spec()).is_ok()
                && input.function_libraries.resolve(call).is_ok())
                || crate::builtin_function_libraries::scene_animator::authorize(
                    &input.library_catalog,
                    call,
                )
                .is_ok() =>
            {
                Some(Self::SceneAnimator)
            }
            Some(HostContextSpec::UiPublicPropertyNumber)
                if (matches!(&call.reference().implementation,cell_blueprint_function::ImplementationRef::Wasm{profile,..} if profile==cell_blueprint_function::PUBLIC_NUMBER_TASK_WASM_PROFILE)
                    && cell_blueprint_function::public_number_host::task_spec(call.spec())
                        .is_ok()
                    && input.function_libraries.resolve(call).is_ok())
                    || crate::builtin_function_libraries::ui_public_property::authorize(
                        &input.library_catalog,
                        call,
                    )
                    .is_ok() =>
            {
                Some(Self::UiPublicProperty)
            }
            _ => None,
        }
    }
}
impl ObjectLibraryAccess {
    pub(super) fn for_input(input: &PreparedRunInput) -> Self {
        let mut result = Self::default();
        for call in input
            .programs
            .values()
            .flat_map(|program| &program.required_library_calls)
        {
            if let Some(kind) = BoundLibraryKind::for_call(input, call) {
                result.grant_mut(kind).available = true;
            }
        }
        result
    }
    fn grant(&self, kind: BoundLibraryKind) -> &Grant {
        match kind {
            BoundLibraryKind::UiValue => &self.ui,
            BoundLibraryKind::SceneAnimator => &self.animator,
            BoundLibraryKind::UiPublicProperty => &self.public_number,
        }
    }
    fn grant_mut(&mut self, kind: BoundLibraryKind) -> &mut Grant {
        match kind {
            BoundLibraryKind::UiValue => &mut self.ui,
            BoundLibraryKind::SceneAnimator => &mut self.animator,
            BoundLibraryKind::UiPublicProperty => &mut self.public_number,
        }
    }
    pub(super) fn bind_run(&mut self, run: RunId) -> Result<(), String> {
        match self.run {
            Some(current) if current != run => Err("对象函数授权属于另一运行".into()),
            Some(_) => Ok(()),
            None => {
                self.run = Some(run);
                for grant in [&mut self.ui, &mut self.animator, &mut self.public_number] {
                    grant.generation = 1;
                    grant.read = grant.available;
                    grant.write = grant.available;
                }
                Ok(())
            }
        }
    }
    pub(super) fn authorize(
        &self,
        kind: BoundLibraryKind,
        run: RunId,
        capability: &str,
    ) -> Result<(), LibraryCallError> {
        let grant = self.grant(kind);
        let allowed = if capability == kind.capability(false) {
            grant.read
        } else if capability == kind.capability(true) {
            grant.write
        } else {
            false
        };
        if self.run != Some(run) || !grant.available || !allowed {
            return Err(kind.denied());
        }
        Ok(())
    }
    fn revoke(
        &mut self,
        kind: BoundLibraryKind,
        run: RunId,
        expected: u64,
        access: Option<SceneAnimatorAccess>,
    ) -> Result<(), LibraryCallError> {
        if self.run != Some(run) {
            return Err(kind.denied());
        }
        let grant = self.grant_mut(kind);
        let enabled = match access {
            None => grant.read || grant.write,
            Some(SceneAnimatorAccess::Read) => grant.read,
            Some(SceneAnimatorAccess::Seek) => grant.write,
        };
        if !grant.available || grant.generation != expected || !enabled {
            return Err(kind.denied());
        }
        match access {
            None => {
                grant.read = false;
                grant.write = false;
            }
            Some(SceneAnimatorAccess::Read) => grant.read = false,
            Some(SceneAnimatorAccess::Seek) => grant.write = false,
        }
        // Retire selected permission first even if the checked generation is exhausted.
        grant.generation = grant
            .generation
            .checked_add(1)
            .ok_or_else(|| kind.denied())?;
        Ok(())
    }
    pub(super) fn revoke_ui(&mut self, run: RunId, expected: u64) -> Result<(), LibraryCallError> {
        self.revoke(BoundLibraryKind::UiValue, run, expected, None)
    }
    pub(super) fn revoke_animator(
        &mut self,
        run: RunId,
        expected: u64,
        access: SceneAnimatorAccess,
    ) -> Result<(), LibraryCallError> {
        self.revoke(BoundLibraryKind::SceneAnimator, run, expected, Some(access))
    }
    pub(super) fn revoke_public_number(
        &mut self,
        run: RunId,
        expected: u64,
        write: bool,
    ) -> Result<(), LibraryCallError> {
        self.revoke(
            BoundLibraryKind::UiPublicProperty,
            run,
            expected,
            Some(if write {
                SceneAnimatorAccess::Seek
            } else {
                SceneAnimatorAccess::Read
            }),
        )
    }
    pub(super) fn public_number_snapshot(
        &self,
        run: RunId,
        state: RunState,
    ) -> Option<PublicNumberAccessSnapshot> {
        let active = matches!(state, RunState::Running | RunState::Paused);
        (self.public_number.available && self.run == Some(run)).then_some(
            PublicNumberAccessSnapshot {
                run,
                generation: self.public_number.generation,
                read_enabled: self.public_number.read && active,
                write_enabled: self.public_number.write && active,
            },
        )
    }
    pub(super) fn ui_snapshot(&self, run: RunId, state: RunState) -> Option<UiValueAccessSnapshot> {
        (self.ui.available && self.run == Some(run)).then_some(UiValueAccessSnapshot {
            run,
            generation: self.ui.generation,
            enabled: (self.ui.read || self.ui.write)
                && matches!(state, RunState::Running | RunState::Paused),
        })
    }
    pub(super) fn animator_snapshot(
        &self,
        run: RunId,
        state: RunState,
    ) -> Option<SceneAnimatorAccessSnapshot> {
        let active = matches!(state, RunState::Running | RunState::Paused);
        (self.animator.available && self.run == Some(run)).then_some(SceneAnimatorAccessSnapshot {
            run,
            generation: self.animator.generation,
            read_enabled: self.animator.read && active,
            seek_enabled: self.animator.write && active,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};
    #[test]
    fn animator_grants_are_separate_from_each_other_and_ui_and_never_transfer_runs() {
        let mut ids = SequenceIdGenerator::new(94_130_000);
        let a = ids.generate();
        let b = ids.generate();
        let mut grants = ObjectLibraryAccess::default();
        grants.ui.available = true;
        grants.animator.available = true;
        grants.bind_run(a).unwrap();
        grants
            .revoke_animator(a, 1, SceneAnimatorAccess::Read)
            .unwrap();
        assert!(
            grants
                .authorize(
                    BoundLibraryKind::SceneAnimator,
                    a,
                    crate::builtin_function_libraries::scene_animator::READ
                )
                .is_err()
        );
        assert!(
            grants
                .authorize(
                    BoundLibraryKind::SceneAnimator,
                    a,
                    crate::builtin_function_libraries::scene_animator::WRITE
                )
                .is_ok()
        );
        assert!(
            grants
                .authorize(
                    BoundLibraryKind::UiValue,
                    a,
                    crate::builtin_function_libraries::ui_value::READ
                )
                .is_ok()
        );
        assert!(
            grants
                .revoke_animator(a, 1, SceneAnimatorAccess::Seek)
                .is_err()
        );
        assert!(
            grants
                .revoke_animator(b, 2, SceneAnimatorAccess::Seek)
                .is_err()
        );
        grants
            .revoke_animator(a, 2, SceneAnimatorAccess::Seek)
            .unwrap();
        assert!(grants.bind_run(b).is_err());
        grants.bind_run(a).unwrap();
        assert!(
            !grants
                .animator_snapshot(a, RunState::Running)
                .unwrap()
                .seek_enabled
        );
        grants.revoke_ui(a, 1).unwrap();
        assert!(!grants.ui_snapshot(a, RunState::Running).unwrap().enabled);
    }
    #[test]
    fn exhausted_generation_closes_selected_access_without_reenabling_other_grants() {
        let mut ids = SequenceIdGenerator::new(94_140_000);
        let run = ids.generate();
        let mut grants = ObjectLibraryAccess::default();
        grants.animator.available = true;
        grants.bind_run(run).unwrap();
        grants.animator.generation = u64::MAX;
        assert!(
            grants
                .revoke_animator(run, u64::MAX, SceneAnimatorAccess::Read)
                .is_err()
        );
        let snapshot = grants.animator_snapshot(run, RunState::Running).unwrap();
        assert!(!snapshot.read_enabled);
        assert!(snapshot.seek_enabled);
        assert!(grants.ui_snapshot(run, RunState::Running).is_none());
    }
}
