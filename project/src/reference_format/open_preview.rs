//! Narrow, read-only Published entrypoint for a first frame before Session recovery.
//! No object obtained here can be installed as an author root or reused by recovery.

/// The exact immutable publication read by this job. Keep the proof until the view is retired.
pub struct ProjectSavedOpenPreview {
    pub project: db::ProjectId,
    pub project_name: String,
    pub publication_generation: u64,
    pub asset: db::AssetId,
    pub kind: db::AssetKind,
    pub display_name: String,
    pub path: db::AssetPath,
    pub revision: db::AssetRevisionId,
    pub author_revision: u64,
    pub head: db::BlobId,
    pub content: db::BlobId,
    pub bytes: Vec<u8>,
    #[cfg(not(target_arch = "wasm32"))]
    seal: native::Source,
    #[cfg(target_arch = "wasm32")]
    _unsupported: std::convert::Infallible,
}
impl ProjectSavedOpenPreview {
    /// Immediately before delivering bytes to the view, recheck identity, authority and HEAD.
    pub fn recheck(&self) -> Result<(), crate::ProjectStoreError> {
        #[cfg(not(target_arch = "wasm32"))]
        return self.seal.check();
        #[cfg(target_arch = "wasm32")]
        match self._unsupported {}
    }
}
#[cfg(not(target_arch = "wasm32"))]
mod native;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use native::read;
