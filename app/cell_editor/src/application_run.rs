//! Editor compatibility view over the shared Player. All installation,
//! rollback, scheduling, debug and stop behavior lives in cell_player.
use crate::run_compile::{PreparedRunInput, RunEntryKind};
use crate::run_input::{FrozenAssetKey, FrozenRunAsset};
use blueprint::{InstanceHandle, OwnerHandle, Value};
#[cfg(test)]
use blueprint::{LocalSource, RuntimeObjectHandle};
use cell_runtime::RunSession;
#[cfg(test)]
use cell_runtime::{HostDispatcher, OwnerKind};
use std::{collections::BTreeMap, sync::Arc};

pub use cell_player::ApplicationHost;

impl cell_player::RuntimeInput for PreparedRunInput {
    type Key = FrozenAssetKey;
    type Asset = FrozenRunAsset;
    fn project(&self) -> cell_id::CellId {
        self.frozen.project.into_raw()
    }
    fn entry(&self) -> cell_player::RunEntryKind {
        match self.entry {
            RunEntryKind::Blueprint => cell_player::RunEntryKind::Blueprint,
            RunEntryKind::Ui => cell_player::RunEntryKind::Ui,
            RunEntryKind::Scene => cell_player::RunEntryKind::Scene,
            RunEntryKind::Prefab => cell_player::RunEntryKind::Prefab,
            RunEntryKind::Effect => cell_player::RunEntryKind::Effect,
        }
    }
    fn root_key(&self) -> Self::Key {
        self.frozen.root
    }
    fn asset(&self, key: Self::Key) -> Result<&Self::Asset, String> {
        self.frozen
            .assets
            .get(&key)
            .ok_or_else(|| "冻结资源缺失".into())
    }
    fn asset_identity(&self, key: Self::Key) -> cell_id::CellId {
        key.asset.into_raw()
    }
    fn is_blueprint(&self, key: Self::Key) -> bool {
        self.frozen
            .assets
            .get(&key)
            .is_some_and(|a| a.kind == db::AssetKind::Blueprint)
    }
    fn resource_reference(&self, key: Self::Key) -> Result<blueprint::FrozenResourceRef, String> {
        crate::run_compile::frozen_reference(&self.frozen, key.asset, key.pinned)
    }
    fn program(&self, key: Self::Key) -> Option<&Arc<blueprint::CompiledProgram>> {
        self.programs.get(&key)
    }
    fn binding_plan(&self, key: Self::Key) -> Option<&blueprint::InstanceBindingPlan> {
        self.binding_plans.get(&key)
    }
    fn resources(&self) -> &[blueprint::FrozenResourceRef] {
        &self.resources
    }
    fn library_types(&self) -> Result<Vec<cell_runtime::LibraryTypeClosureCandidate>, String> {
        crate::frozen_library_types::candidates(self)
    }
}

pub fn prepare_runtime_instance(
    input: &PreparedRunInput,
    key: FrozenAssetKey,
    session: &mut RunSession,
    host: &mut impl ApplicationHost<FrozenRunAsset>,
    owner: OwnerHandle,
) -> Result<Option<InstanceHandle>, String> {
    cell_player::prepare_runtime_instance(input, key, session, host, owner)
}

pub fn prepare_runtime_instance_with_overrides(
    input: &PreparedRunInput,
    key: FrozenAssetKey,
    session: &mut RunSession,
    host: &mut impl ApplicationHost<FrozenRunAsset>,
    owner: OwnerHandle,
    overrides: BTreeMap<blueprint_editor::VariableId, Value>,
) -> Result<Option<InstanceHandle>, String> {
    cell_player::prepare_runtime_instance_with_overrides(
        input, key, session, host, owner, overrides,
    )
}

/// This view retains author inspection APIs for existing editor callers; it owns
/// no second session, tick flag, owner handles, or lifecycle implementation.
pub struct ApplicationRun(cell_player::ApplicationRun<PreparedRunInput>);
impl ApplicationRun {
    pub fn start(
        input: Arc<PreparedRunInput>,
        host: &mut impl ApplicationHost<FrozenRunAsset>,
    ) -> Result<Self, String> {
        Self::start_with_debug_policies(input, host, Vec::new())
    }
    pub fn start_with_debug_policies(
        input: Arc<PreparedRunInput>,
        host: &mut impl ApplicationHost<FrozenRunAsset>,
        policies: Vec<(blueprint::DefinitionSourceKey, blueprint::DebugPolicy)>,
    ) -> Result<Self, String> {
        cell_player::ApplicationRun::start_with_options(
            input,
            host,
            policies,
            Default::default(),
            blueprint::DebugCapturePolicy::editor(),
        )
        .map(Self)
    }
    #[cfg(test)]
    pub(crate) fn start_with_test_limits(
        input: Arc<PreparedRunInput>,
        host: &mut impl ApplicationHost<FrozenRunAsset>,
        policies: Vec<(blueprint::DefinitionSourceKey, blueprint::DebugPolicy)>,
        limits: cell_runtime::RunLimits,
    ) -> Result<Self, String> {
        cell_player::ApplicationRun::start_with_options(
            input,
            host,
            policies,
            limits,
            blueprint::DebugCapturePolicy::editor(),
        )
        .map(Self)
    }
    pub fn prepared_input(&self) -> &PreparedRunInput {
        self.0.input()
    }
    pub fn frozen_input(&self) -> &crate::run_input::FrozenRunInput {
        &self.0.input().frozen
    }
}
impl std::ops::Deref for ApplicationRun {
    type Target = cell_player::ApplicationRun<PreparedRunInput>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for ApplicationRun {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "application_run_tests.rs"]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "application_run_project_probe_tests.rs"]
mod project_probe_tests;
