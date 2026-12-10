//! Shared in-memory entry and resource selectors. These are not publication identities;
//! publication resolves every optional pin to an exact `ResourceSourceKey`.
use db::{AssetId, AssetRevisionId};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct RuntimeAssetKey {
    pub asset: AssetId,
    pub pinned: Option<AssetRevisionId>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuntimeEntryKind {
    Blueprint,
    Ui,
    Scene,
    Prefab,
    Effect,
}
