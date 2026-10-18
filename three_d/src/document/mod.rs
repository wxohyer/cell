//! Authoritative Scene and single-root Prefab documents.

mod material_bindings;
mod prefab;
mod scene;
mod scene_codec;
mod section;
pub use section::{SceneSectionPlane, SectionKeepSide};

pub use material_bindings::*;
pub use prefab::{PrefabDocument, PrefabDocumentError};
pub use scene::*;

mod prefab_import;
pub use prefab_import::{PREFAB_MODEL_BINDING, PrefabImportDraft};

mod effects;
pub use effects::*;

#[cfg(test)]
mod behavior_format_tests;

mod behavior;
pub use behavior::{SceneBehaviorAttachment, SceneBehaviorResource, SceneBehaviorTarget};

pub mod resource_refs;
