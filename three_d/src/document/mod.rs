//! Authoritative Scene and single-root Prefab documents.

mod prefab;
mod scene;

pub use prefab::{PrefabDocument, PrefabDocumentError};
pub use scene::*;

mod prefab_import;
pub use prefab_import::{PREFAB_MODEL_BINDING, PrefabImportDraft};
