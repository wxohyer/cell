use blueprint::{CompiledProgram, FrozenResourceRef, InstanceBindingPlan, ResourceKind};
use cell_id::CellId;
use cell_runtime::LibraryTypeClosureCandidate;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RunEntryKind {
    Blueprint,
    Ui,
    Scene,
    /// Standalone Prefab is a trial entry, not a project main.
    Prefab,
    /// Standalone Effect is a trial entry, not a project main.
    Effect,
}

/// An immutable view over a fully prepared runtime closure. Implementations must
/// remain stable for the lifetime of a Run: author changes create a new input.
/// Keys and payloads are generic so the editor can bridge existing frozen data
/// without copying it or giving this crate knowledge of author-side types.
pub trait RuntimeInput {
    type Key: Copy;
    type Asset;

    /// Trusted local installation lifetime, separate from package declarations.
    /// Editor session inputs retain their existing independent approval policy.
    fn admit_run(&self, _run: blueprint::RunId) -> Result<(), String> {
        Ok(())
    }
    fn validate_run(&self, _run: blueprint::RunId) -> Result<(), String> {
        Ok(())
    }
    fn retire_run(&self, _run: blueprint::RunId) {}

    fn project(&self) -> CellId;
    fn entry(&self) -> RunEntryKind;
    fn root_key(&self) -> Self::Key;
    fn asset(&self, key: Self::Key) -> Result<&Self::Asset, String>;
    fn asset_identity(&self, key: Self::Key) -> CellId;
    fn is_blueprint(&self, key: Self::Key) -> bool;
    fn resource_reference(&self, key: Self::Key) -> Result<FrozenResourceRef, String>;
    fn program(&self, key: Self::Key) -> Option<&Arc<CompiledProgram>>;
    fn binding_plan(&self, key: Self::Key) -> Option<&InstanceBindingPlan>;
    fn resources(&self) -> &[FrozenResourceRef];
    /// Candidates are declarations, never authorization. RunSession asks the
    /// actual Host to approve each complete closure before installing it.
    fn library_types(&self) -> Result<Vec<LibraryTypeClosureCandidate>, String>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct RuntimeAssetKey {
    pub asset: CellId,
    pub pinned: Option<CellId>,
}

/// Domain runtime bytes, already transformed by a compiler/publisher. These bytes
/// contain no required Project storage location or author session metadata.
#[derive(Clone, Debug)]
pub struct RuntimeAsset {
    pub source: FrozenResourceRef,
    pub payload: Arc<[u8]>,
}

/// Native and WASM share this prepared, platform-independent execution input.
/// Loading/decoding and local capability grants stay in the composition root.
#[derive(Clone, Debug)]
pub struct RuntimeDescriptor {
    pub project: CellId,
    pub entry: RunEntryKind,
    pub root: RuntimeAssetKey,
    pub assets: BTreeMap<RuntimeAssetKey, RuntimeAsset>,
    pub programs: BTreeMap<RuntimeAssetKey, Arc<CompiledProgram>>,
    pub binding_plans: BTreeMap<RuntimeAssetKey, InstanceBindingPlan>,
    pub resources: Vec<FrozenResourceRef>,
    pub library_types: Vec<LibraryTypeClosureCandidate>,
}

impl RuntimeInput for RuntimeDescriptor {
    type Key = RuntimeAssetKey;
    type Asset = RuntimeAsset;

    fn project(&self) -> CellId {
        self.project
    }
    fn entry(&self) -> RunEntryKind {
        self.entry
    }
    fn root_key(&self) -> Self::Key {
        self.root
    }
    fn asset(&self, key: Self::Key) -> Result<&Self::Asset, String> {
        let asset = self.assets.get(&key).ok_or("运行资源缺失")?;
        if asset.source.project != self.project || asset.source.resource != key.asset {
            return Err("运行资源完整身份不匹配".into());
        }
        if let Some(revision) = key.pinned
            && asset.source.version != (blueprint::ResourceVersion::Published { revision })
        {
            return Err("运行资源固定版本不匹配".into());
        }
        Ok(asset)
    }
    fn asset_identity(&self, key: Self::Key) -> CellId {
        key.asset
    }
    fn is_blueprint(&self, key: Self::Key) -> bool {
        self.assets
            .get(&key)
            .is_some_and(|a| a.source.kind == ResourceKind::Blueprint)
    }
    fn resource_reference(&self, key: Self::Key) -> Result<FrozenResourceRef, String> {
        self.asset(key).map(|a| a.source)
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
    fn library_types(&self) -> Result<Vec<LibraryTypeClosureCandidate>, String> {
        Ok(self.library_types.clone())
    }
}
