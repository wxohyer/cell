//! Author inspection/output adapter over the one shared application dispatcher.
use crate::{
    application_run::ApplicationHost,
    output_service::{OutputOrigin, OutputSource},
    run_compile::{PreparedRunInput, RunEntryKind},
    run_input::FrozenRunAsset,
    runtime_ui_host::RuntimeUiHost,
};
use blueprint::*;
pub(crate) use cell_player::application_runtime_host::{
    PublicNumberAccess, PublicNumberAccessSnapshot, SceneAnimatorAccess,
    SceneAnimatorAccessSnapshot, UiValueAccessSnapshot, supports_function_release_profile,
};
use cell_runtime::{HostDispatcher, OwnerKind, RunSession, RunState};
use std::{
    collections::BTreeMap,
    ops::{Deref, DerefMut},
    sync::Arc,
};
#[derive(Clone, Debug)]
pub(crate) struct RuntimeOutput {
    pub message: RuntimeMessage,
    pub origin: OutputSource,
}
impl Deref for RuntimeOutput {
    type Target = RuntimeMessage;
    fn deref(&self) -> &Self::Target {
        &self.message
    }
}

pub(crate) struct ApplicationRuntimeHost {
    pub(crate) core: cell_player::application_runtime_host::ApplicationRuntimeHost,
    input: Arc<PreparedRunInput>,
}
impl ApplicationRuntimeHost {
    pub(crate) fn new(input: Arc<PreparedRunInput>, ui: RuntimeUiHost) -> Result<Self, String> {
        if ui.frozen_input().frozen.fingerprint != input.frozen.fingerprint {
            return Err("运行UI与应用的冻结来源不一致".into());
        }
        let ui = ui.into_player();
        let prepared = ui.frozen_input().clone();
        let core =
            cell_player::application_runtime_host::ApplicationRuntimeHost::new(prepared, ui)?;
        Ok(Self { core, input })
    }
    pub(crate) fn frozen_input(&self) -> &Arc<PreparedRunInput> {
        &self.input
    }
    pub(crate) fn take_outputs(&mut self) -> Vec<RuntimeOutput> {
        self.core
            .take_outputs()
            .into_iter()
            .map(|output| {
                let origin = match output.host_kind {
                    OwnerKind::Ui => OutputOrigin::Ui,
                    OwnerKind::Scene | OwnerKind::Prefab => OutputOrigin::Scene,
                    OwnerKind::Blueprint | OwnerKind::Application => OutputOrigin::Blueprint,
                };
                let key = self.input.frozen.assets.iter().find(|(key, _)| {
                    crate::run_compile::frozen_reference(&self.input.frozen, key.asset, key.pinned)
                        .ok()
                        == Some(output.host_source)
                });
                let display_name = key
                    .map(|(_, asset)| {
                        asset
                            .path
                            .as_str()
                            .rsplit('/')
                            .next()
                            .unwrap_or(asset.path.as_str())
                            .to_owned()
                    })
                    .unwrap_or_else(|| output.host_source.resource.to_string());
                RuntimeOutput {
                    message: output.message,
                    origin: OutputSource {
                        origin,
                        asset: Some(db::AssetId::from_raw(output.host_source.resource)),
                        display_name,
                    },
                }
            })
            .collect()
    }
    pub(crate) fn deliver_scene_preparation(
        &mut self,
        sequence: u64,
        result: Result<crate::frozen_scene_input::PreparedSceneRuntimeInput, String>,
    ) -> Result<bool, cell_player::runtime_scene_host::RuntimeSceneHostError> {
        let result =
            result.and_then(|prepared| crate::player_input::prepare_scene(&self.input, prepared));
        self.core.scene_host.deliver_preparation(sequence, result)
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
            .ok_or("运行资产不在作者冻结闭包")?;
        if original.fingerprint != asset.fingerprint
            || original.bytes.as_ref() != asset.bytes.as_ref()
            || original.kind != asset.kind
        {
            return Err("运行资产与作者冻结来源不匹配".into());
        }
        self.core
            .prepared_input()
            .frozen
            .assets
            .get(&asset.key)
            .cloned()
            .ok_or_else(|| "运行资产不在已准备闭包".into())
    }
}
impl Deref for ApplicationRuntimeHost {
    type Target = cell_player::application_runtime_host::ApplicationRuntimeHost;
    fn deref(&self) -> &Self::Target {
        &self.core
    }
}
impl DerefMut for ApplicationRuntimeHost {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}
cell_player::delegate_host_dispatcher!(ApplicationRuntimeHost, core);
impl ApplicationHost<FrozenRunAsset> for ApplicationRuntimeHost {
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
fn constructor_overrides(
    input: &PreparedRunInput,
    key: crate::run_input::FrozenAssetKey,
    properties: &BTreeMap<
        blueprint_editor::ExportId,
        ui_editor::resource_instance::UiConstructorProperty,
    >,
) -> Result<BTreeMap<blueprint_editor::VariableId, Value>, String> {
    crate::player_input::constructor_overrides(input, key, properties)
}
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "application_runtime_blueprint_tests.rs"]
mod blueprint_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "application_runtime_navigation_tests.rs"]
mod navigation_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "application_runtime_host_tests.rs"]
pub(crate) mod tests;
