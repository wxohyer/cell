//! Author-input adapter to the single shared Scene Host.
#[cfg(test)]
use crate::run_compile::{PreparedRunInput, frozen_reference};
#[cfg(test)]
use crate::run_input::{FrozenAssetKey, FrozenRunAsset};
#[cfg(test)]
use blueprint::*;
#[cfg(test)]
use cell_3d::{asset::*, document::*, projection::*};
#[cfg(test)]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
#[cfg(test)]
use cell_player::ApplicationHost;
pub use cell_player::runtime_scene_host::*;
#[cfg(test)]
use cell_runtime::{HostDispatcher, OwnerKind, RunSession, RunState};
#[cfg(test)]
use cell_storage::OperationContext;
#[cfg(test)]
use std::collections::BTreeMap;
#[cfg(test)]
use std::{
    ops::{Deref, DerefMut},
    sync::Arc,
};
#[cfg(test)]
pub(crate) struct RuntimeSceneHost {
    pub(crate) core: cell_player::runtime_scene_host::RuntimeSceneHost,
    input: Arc<PreparedRunInput>,
}
#[cfg(test)]
impl RuntimeSceneHost {
    pub(crate) fn new(input: Arc<PreparedRunInput>) -> Self {
        let (mut prepared, mut failure) = match crate::player_input::prepare_metadata(&input) {
            Ok(prepared) => (prepared, None),
            Err(reason) => (
                crate::runtime_ui_host::unavailable_context(&input),
                Some(reason),
            ),
        };
        if failure.is_none() {
            for (key, scene) in &input.scenes {
                match crate::player_input::prepare_scene(&input, scene.as_ref().clone()) {
                    Ok(source) => {
                        prepared.scenes.insert(*key, Arc::new(source));
                    }
                    Err(reason) => {
                        failure = Some(reason);
                        break;
                    }
                }
            }
        }
        let mut core = cell_player::runtime_scene_host::RuntimeSceneHost::new(Arc::new(prepared));
        if let Some(reason) = failure {
            core.reject_prepared_input(reason);
        }
        Self { core, input }
    }
    fn player_asset(
        &self,
        asset: &FrozenRunAsset,
    ) -> Result<cell_player::prepared::PlayerRunAsset, String> {
        let original = self
            .input
            .frozen
            .assets
            .get(&asset.key)
            .ok_or("Scene frozen asset identity missing")?;
        if original.fingerprint != asset.fingerprint
            || original.bytes.as_ref() != asset.bytes.as_ref()
        {
            return Err(RuntimeSceneHostError::InvalidHandle.to_string());
        }
        self.core
            .frozen_input()
            .frozen
            .assets
            .get(&asset.key)
            .cloned()
            .ok_or_else(|| "prepared Scene resource missing".into())
    }
    pub(crate) fn supply_snapshot(
        &mut self,
        input: crate::frozen_scene_input::PreparedSceneRuntimeInput,
    ) -> Result<(), RuntimeSceneHostError> {
        let prepared = crate::player_input::prepare_scene(&self.input, input)
            .map_err(RuntimeSceneHostError::Preparation)?;
        self.core.supply_snapshot(prepared)
    }
    pub(crate) fn deliver_preparation(
        &mut self,
        sequence: u64,
        result: Result<crate::frozen_scene_input::PreparedSceneRuntimeInput, String>,
    ) -> Result<bool, RuntimeSceneHostError> {
        let result =
            result.and_then(|prepared| crate::player_input::prepare_scene(&self.input, prepared));
        self.core.deliver_preparation(sequence, result)
    }
}
#[cfg(test)]
impl Deref for RuntimeSceneHost {
    type Target = cell_player::runtime_scene_host::RuntimeSceneHost;
    fn deref(&self) -> &Self::Target {
        &self.core
    }
}
#[cfg(test)]
impl DerefMut for RuntimeSceneHost {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}
#[cfg(test)]
cell_player::delegate_host_dispatcher!(RuntimeSceneHost, core);
#[cfg(test)]
impl ApplicationHost<FrozenRunAsset> for RuntimeSceneHost {
    fn prepare_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
    ) -> Result<Vec<LocalSource>, String> {
        let asset = self.player_asset(asset)?;
        self.core.prepare_asset(owner, &asset)
    }
    fn prepare_binding_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
        site: BindingOwner,
    ) -> Result<Vec<OwnerLocalSource>, String> {
        let asset = self.player_asset(asset)?;
        self.core.prepare_binding_asset(owner, &asset, site)
    }
    fn bind_binding_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(OwnerLocalSource, RuntimeObjectHandle)],
    ) -> Result<(), String> {
        self.core.bind_binding_objects(owner, objects)
    }
    fn declare_ui_slots(
        &mut self,
        session: &mut RunSession,
        owner: OwnerHandle,
    ) -> Result<(), String> {
        self.core.declare_ui_slots(session, owner)
    }
    fn bind_instance(
        &mut self,
        owner: OwnerHandle,
        instance: Option<InstanceHandle>,
    ) -> Result<(), String> {
        self.core.bind_instance(owner, instance)
    }
    fn bind_objects(
        &mut self,
        owner: OwnerHandle,
        objects: &[(LocalSource, RuntimeObjectHandle)],
    ) -> Result<(), String> {
        self.core.bind_objects(owner, objects)
    }
    fn prepare_runtime_children(
        &mut self,
        session: &mut RunSession,
        owner: OwnerHandle,
    ) -> Result<(), String> {
        self.core.prepare_runtime_children(session, owner)
    }
}
#[cfg(test)]
#[path = "runtime_scene_host/library_animator/tests.rs"]
mod library_animator_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "runtime_scene_host/tests.rs"]
mod tests;
