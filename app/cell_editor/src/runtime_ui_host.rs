//! Author preparation compatibility adapter over the one shared Player UI Host.
#[cfg(test)]
use crate::run_compile::frozen_reference;
#[cfg(test)]
use crate::run_input::FrozenAssetKey;
use crate::{run_compile::PreparedRunInput, run_input::FrozenRunAsset};
use blueprint::*;
#[cfg(test)]
use cell_id::{IdGeneratorExt, SystemIdGenerator};
pub use cell_player::ui::host::*;
use cell_player::{
    ApplicationHost,
    prepared::{PlayerResourceDirectory, PlayerRunAsset, PreparedPlayerInput, RuntimeEntryPolicy},
};
use cell_runtime::RunSession;
#[cfg(test)]
use cell_runtime::{HostDispatcher, OwnerKind, RunState};
use eui::{SharedFontAtlas, SharedImageAtlas, Theme, WidgetFactoryRegistry};
#[cfg(test)]
use eui::{UiEventKind, UiInput};
#[cfg(test)]
use math::Vec2;
#[cfg(test)]
use std::collections::VecDeque;
use std::{collections::BTreeMap, sync::Arc};
#[cfg(test)]
use ui_editor::UiNodeId;
#[cfg(test)]
use ui_editor::layout_document::LayoutBudget;
#[cfg(test)]
use ui_editor_frontend::runtime_instance::{RuntimeInputGate, RuntimeUiEventKind};

pub struct RuntimeUiHost {
    pub(crate) core: cell_player::ui::host::RuntimeUiHost,
    input: Arc<PreparedRunInput>,
}
impl RuntimeUiHost {
    pub fn new(
        input: Arc<PreparedRunInput>,
        registry: WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
    ) -> Self {
        Self::with_limits(input, registry, font, images, theme, Default::default())
    }
    pub fn with_limits(
        input: Arc<PreparedRunInput>,
        registry: WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
        limits: RuntimeUiHostLimits,
    ) -> Self {
        let (prepared, failure) = match crate::author_run_service::prepare_player(&input, &registry)
        {
            Ok(prepared) => (prepared, None),
            Err(error) => {
                // A rejected candidate owns no decodable author payload and can
                // never prepare an Owner; the shared Host latches this failure.
                let metadata = crate::player_input::prepare_metadata(&input)
                    .unwrap_or_else(|_| unavailable_context(&input));
                (Arc::new(metadata), Some(error))
            }
        };
        let mut core = cell_player::ui::host::RuntimeUiHost::with_limits(
            prepared, registry, font, images, theme, limits,
        );
        if let Some(error) = failure {
            core.reject_prepared_input(error);
        }
        Self { core, input }
    }
    pub(crate) fn into_player(self) -> cell_player::ui::host::RuntimeUiHost {
        self.core
    }
    pub fn frozen_input(&self) -> &Arc<PreparedRunInput> {
        &self.input
    }
    fn player_asset(&self, asset: &FrozenRunAsset) -> Result<PlayerRunAsset, String> {
        let original = self
            .input
            .frozen
            .assets
            .get(&asset.key)
            .ok_or("UI frozen asset identity is missing")?;
        if original.fingerprint != asset.fingerprint
            || original.bytes.as_ref() != asset.bytes.as_ref()
        {
            return Err(RuntimeUiHostError::InvalidHandle.to_string());
        }
        self.core
            .frozen_input()
            .frozen
            .assets
            .get(&asset.key)
            .cloned()
            .ok_or_else(|| "prepared UI runtime resource is missing".into())
    }
    pub(crate) fn prepare_binding_asset(
        &mut self,
        owner: OwnerHandle,
        asset: &FrozenRunAsset,
        site: BindingOwner,
    ) -> Result<Vec<OwnerLocalSource>, String> {
        let asset = self.player_asset(asset)?;
        self.core.prepare_binding_asset(owner, &asset, site)
    }
}
pub(crate) fn unavailable_context(input: &Arc<PreparedRunInput>) -> PreparedPlayerInput {
    PreparedPlayerInput {
        published_content_id: None,
        installation: None,
        library_catalog: Arc::default(),
        function_libraries: Arc::default(),
        sync_functions: Arc::default(),
        frozen: Arc::new(PlayerResourceDirectory {
            project: input.frozen.project,
            root: input.frozen.root,
            assets: BTreeMap::new(),
            floating: BTreeMap::new(),
        }),
        entry: input.entry,
        entry_policy: RuntimeEntryPolicy::ProjectMain,
        programs: BTreeMap::new(),
        binding_plans: BTreeMap::new(),
        resources: Vec::new(),
        library_types: Vec::new(),
        scenes: BTreeMap::new(),
        effects: BTreeMap::new(),
        ui_documents: BTreeMap::new(),
        constructor_overrides: BTreeMap::new(),
        resource_retention: Vec::new(),
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        native_helper: None,
    }
}
impl std::ops::Deref for RuntimeUiHost {
    type Target = cell_player::ui::host::RuntimeUiHost;
    fn deref(&self) -> &Self::Target {
        &self.core
    }
}
impl std::ops::DerefMut for RuntimeUiHost {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.core
    }
}
cell_player::delegate_host_dispatcher!(RuntimeUiHost, core);
impl ApplicationHost<FrozenRunAsset> for RuntimeUiHost {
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
        RuntimeUiHost::prepare_binding_asset(self, owner, asset, site)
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
#[path = "runtime_ui_host/library_number.rs"]
mod library_number;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "runtime_ui_host/plan_tests.rs"]
mod plan_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "runtime_ui_host/resource_tests.rs"]
mod resource_tests;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "runtime_ui_host/tests.rs"]
mod tests;
