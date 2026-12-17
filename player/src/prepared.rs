//! Prepared domain execution input. No Project session, author revisions,
//! editor document bytes, or serialized execution grants enter this context.
use crate::{
    RuntimeInput,
    functions::{PreparedFunctionLibraries, PreparedSyncLibraries},
};
use blueprint::{CompiledProgram, FrozenResourceRef, InstanceBindingPlan, ResourceKind};
use cell_blueprint_function::LibraryCatalogEntry;
use cell_resources::{RuntimeAssetKey, RuntimeEntryKind};
use std::{collections::BTreeMap, sync::Arc};

pub use cell_resources::RuntimeAssetKey as FrozenAssetKey;
pub use cell_resources::RuntimeEntryKind as RunEntryKind;

#[derive(Clone, Debug)]
pub struct PlayerRunAsset {
    pub key: RuntimeAssetKey,
    pub path: db::AssetPath,
    pub kind: db::AssetKind,
    pub fingerprint: db::BlobId,
    pub source: Option<FrozenResourceRef>,
    /// Charged logical source allocation; no author document is retained.
    pub logical_bytes: usize,
    /// Authorized encoded sound source, decoded lazily on a Blueprint playback request.
    pub audio: Option<EncodedAudio>,
}

#[derive(Clone)]
pub enum EncodedAudio {
    Shared(Arc<[u8]>),
    Frozen(Arc<Vec<u8>>),
}

impl std::fmt::Debug for EncodedAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let len = match self {
            Self::Shared(bytes) => bytes.len(),
            Self::Frozen(bytes) => bytes.len(),
        };
        write!(f, "EncodedAudio({len} bytes)")
    }
}

impl EncodedAudio {
    pub(crate) fn decode(&self) -> Result<Arc<cell_audio::AudioClip>, String> {
        cell_audio::decode_clip(match self {
            Self::Shared(bytes) => bytes.clone(),
            Self::Frozen(bytes) => Arc::from(bytes.as_slice()),
        })
    }
}
#[derive(Clone, Debug)]
pub struct PlayerResourceDirectory {
    pub project: db::ProjectId,
    pub root: RuntimeAssetKey,
    pub assets: BTreeMap<RuntimeAssetKey, PlayerRunAsset>,
    pub floating: BTreeMap<db::AssetId, RuntimeAssetKey>,
}
#[derive(Clone)]
pub struct PreparedSceneRuntimeInput {
    pub key: RuntimeAssetKey,
    pub source: Arc<cell_resources::scene::SceneRuntimeSnapshot>,
    pub versions: BTreeMap<cell_3d::projection::ResourceVersion, RuntimeAssetKey>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuntimeEntryPolicy {
    ProjectMain,
    StandalonePrefab,
    StandaloneEffect,
}

pub struct PreparedPlayerInput {
    /// Verified release content, paired with a local, non-serializable lease.
    pub published_content_id: Option<[u8; 32]>,
    pub installation: Option<crate::functions::FunctionInstallationLease>,
    pub library_catalog: Arc<Vec<LibraryCatalogEntry>>,
    pub function_libraries: Arc<PreparedFunctionLibraries>,
    pub sync_functions: Arc<PreparedSyncLibraries>,
    pub frozen: Arc<PlayerResourceDirectory>,
    pub entry: RuntimeEntryKind,
    pub entry_policy: RuntimeEntryPolicy,
    pub programs: BTreeMap<RuntimeAssetKey, Arc<CompiledProgram>>,
    pub binding_plans: BTreeMap<RuntimeAssetKey, InstanceBindingPlan>,
    pub resources: Vec<FrozenResourceRef>,
    pub library_types: Vec<cell_runtime::LibraryTypeClosureCandidate>,
    pub scenes: BTreeMap<RuntimeAssetKey, Arc<PreparedSceneRuntimeInput>>,
    pub effects: BTreeMap<RuntimeAssetKey, Arc<cell_3d::effects::EffectAsset>>,
    pub ui_documents: BTreeMap<
        RuntimeAssetKey,
        Arc<crate::ui::prepared_scene::PreparedUiDocument<FrozenResourceRef>>,
    >,
    /// Static resource mounts carry already compiled variable initializers.
    pub constructor_overrides: BTreeMap<
        (RuntimeAssetKey, cell_ui::UiInstanceId),
        BTreeMap<blueprint_definition::VariableId, blueprint::Value>,
    >,
    #[cfg(all(unix, not(target_arch = "wasm32")))]
    pub native_helper: Option<crate::platform::NativeHelperProvider>,
    /// Passive, non-serializable budget ownership. No authority or callback API.
    /// Keep last so decoded domain owners retire before their admission credits.
    pub resource_retention: Vec<Arc<dyn Send + Sync>>,
}

pub fn frozen_reference(
    directory: &PlayerResourceDirectory,
    asset: db::AssetId,
    pinned: Option<db::AssetRevisionId>,
) -> Result<FrozenResourceRef, String> {
    Ok(frozen_asset(directory, asset, pinned)?.1)
}

pub(crate) fn frozen_asset(
    directory: &PlayerResourceDirectory,
    asset: db::AssetId,
    pinned: Option<db::AssetRevisionId>,
) -> Result<(&PlayerRunAsset, FrozenResourceRef), String> {
    let key = RuntimeAssetKey { asset, pinned };
    let value = directory
        .assets
        .get(&key)
        .or_else(|| {
            pinned
                .is_none()
                .then(|| directory.floating.get(&asset))
                .flatten()
                .and_then(|key| directory.assets.get(key))
        })
        .ok_or("资源引用不在精确运行闭包")?;
    let source = value.source.ok_or("该元数据资源没有可绑定的运行引用")?;
    if source.project != directory.project.into_raw() || source.resource != asset.into_raw() {
        return Err("运行资源完整身份不匹配".into());
    }
    if let Some(revision) = pinned
        && source.version
            != (blueprint::ResourceVersion::Published {
                revision: revision.into_raw(),
            })
    {
        return Err("运行资源固定版本不匹配".into());
    }
    Ok((value, source))
}
impl PreparedPlayerInput {
    pub fn validate_installation(&self) -> Result<(), String> {
        match (&self.published_content_id, &self.installation) {
            (None, None) => {}
            (Some(content), Some(lease)) if *content == lease.content_id() && lease.is_active() => {
            }
            _ => return Err("发行内容与本次安装执行许可不匹配或已撤销".into()),
        }
        for implementation in &self.function_libraries.implementations {
            implementation
                .grant
                .validate_installation(self.installation.as_ref(), &implementation.entry)?;
        }
        for implementation in &self.sync_functions.implementations {
            implementation
                .grant
                .validate_installation(self.installation.as_ref(), &implementation.entry)?;
        }
        Ok(())
    }
}
impl RuntimeInput for PreparedPlayerInput {
    fn admit_run(&self, run: blueprint::RunId) -> Result<(), String> {
        self.validate_installation()?;
        if let Some(lease) = &self.installation {
            lease.claim_run(run)?;
        }
        Ok(())
    }
    fn validate_run(&self, run: blueprint::RunId) -> Result<(), String> {
        // The Arc is immutable after admission. Do not rehash every function
        // contract each frame; exact grants are checked again at dispatch.
        match (&self.published_content_id, &self.installation) {
            (None, None) => Ok(()),
            (Some(content), Some(lease)) if *content == lease.content_id() => {
                lease.validate_run(run)
            }
            _ => Err("发行内容与安装许可不匹配".into()),
        }
    }
    fn retire_run(&self, run: blueprint::RunId) {
        if let Some(lease) = &self.installation {
            lease.retire_run(run);
        }
    }

    type Key = RuntimeAssetKey;
    type Asset = PlayerRunAsset;
    fn project(&self) -> cell_id::CellId {
        self.frozen.project.into_raw()
    }
    fn entry(&self) -> crate::RunEntryKind {
        match self.entry {
            RuntimeEntryKind::Blueprint => crate::RunEntryKind::Blueprint,
            RuntimeEntryKind::Ui => crate::RunEntryKind::Ui,
            RuntimeEntryKind::Scene => crate::RunEntryKind::Scene,
            RuntimeEntryKind::Prefab => crate::RunEntryKind::Prefab,
            RuntimeEntryKind::Effect => crate::RunEntryKind::Effect,
        }
    }
    fn root_key(&self) -> Self::Key {
        self.frozen.root
    }
    fn asset(&self, key: Self::Key) -> Result<&Self::Asset, String> {
        self.frozen
            .assets
            .get(&key)
            .ok_or_else(|| "运行资源缺失".into())
    }
    fn asset_identity(&self, key: Self::Key) -> cell_id::CellId {
        key.asset.into_raw()
    }
    fn is_blueprint(&self, key: Self::Key) -> bool {
        self.frozen.assets.get(&key).is_some_and(|a| {
            a.source
                .is_some_and(|source| source.kind == ResourceKind::Blueprint)
        })
    }
    fn resource_reference(&self, key: Self::Key) -> Result<FrozenResourceRef, String> {
        frozen_reference(&self.frozen, key.asset, key.pinned)
    }
    fn program(&self, key: Self::Key) -> Option<&Arc<CompiledProgram>> {
        self.programs.get(&key)
    }
    fn binding_plan(&self, key: Self::Key) -> Option<&InstanceBindingPlan> {
        self.binding_plans.get(&key)
    }
    fn resources(&self) -> &[FrozenResourceRef] {
        &self.resources
    }
    fn library_types(&self) -> Result<Vec<cell_runtime::LibraryTypeClosureCandidate>, String> {
        Ok(self.library_types.clone())
    }
}
