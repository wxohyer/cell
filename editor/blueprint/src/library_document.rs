//! Current baseline-1 Blueprint Library codec for an independent asset.
use crate::*;
use cell_project::{ProjectCommandError, ProjectDomainAssetReference, ProjectErrorCode};
pub type LibraryDocument = BlueprintLibraryDocument<ProjectDomainAssetReference>;
fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
pub fn decode_library(bytes: &[u8]) -> Result<LibraryDocument, ProjectCommandError> {
    crate::codec_work_observation::record(0);
    if bytes.len() > 32 * 1024 * 1024 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "Blueprint Library document byte budget exceeded",
        ));
    }
    let document: LibraryDocument =
        serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
    document
        .validate(Default::default())
        .map_err(|e| invalid(e.to_string()))?;
    Ok(document)
}
pub fn encode_library(document: &LibraryDocument) -> Result<Vec<u8>, ProjectCommandError> {
    crate::codec_work_observation::record(1);
    document
        .validate(Default::default())
        .map_err(|e| invalid(e.to_string()))?;
    let bytes = serde_json::to_vec_pretty(document).map_err(|e| invalid(e.to_string()))?;
    if bytes.len() > 32 * 1024 * 1024 {
        return Err(ProjectCommandError::new(
            ProjectErrorCode::BudgetExceeded,
            "Blueprint Library document byte budget exceeded",
        ));
    }
    Ok(bytes)
}
pub fn library_asset_kind() -> db::AssetKind {
    db::AssetKind::Custom("blueprint_library".into())
}

pub fn resource_kind_for_asset(
    kind: &db::AssetKind,
) -> Result<crate::ResourceKind, cell_project::ProjectCommandError> {
    use crate::ResourceKind as R;
    use db::AssetKind as A;
    Ok(match kind {
        A::Blueprint => R::Blueprint,
        A::Scene => R::Scene,
        A::Prefab => R::Prefab,
        A::Model => R::Model,
        A::Material => R::Material,
        A::Texture => R::Texture,
        A::Animation => R::Animation,
        A::Custom(name) if name == "ui" => R::Ui,
        A::Custom(name) if name == "blueprint_library" => R::BlueprintLibrary,
        A::Custom(name) if name == "cell.effect" => R::Effect,
        A::Custom(name) if name == "gaussian-splat" => R::Gaussian,
        _ => {
            return Err(cell_project::ProjectCommandError::new(
                cell_project::ProjectErrorCode::Unsupported,
                "asset category has no runtime resource contract",
            ));
        }
    })
}

/// Read-only context metadata from the Library's declared abstract resource contracts.
pub fn library_binding_context(
    document: &LibraryDocument,
) -> crate::inspector_schema::LibraryBindingContext {
    let public_ui_imports = document
        .definition
        .imports
        .iter()
        .filter(|import| {
            matches!(
                document.requirements.bindings.get(&import.binding),
                Some(BindingRequirement::Resource {
                    resource_kind: ResourceKind::Ui,
                    ..
                })
            )
        })
        .map(|import| import.id)
        .collect();
    let bindings = document
        .requirements
        .bindings
        .iter()
        .filter_map(|(id, requirement)| match requirement {
            BindingRequirement::Local { object_kind } => Some((*id, *object_kind)),
            _ => None,
        })
        .collect();
    crate::inspector_schema::LibraryBindingContext {
        host_kind: document.requirements.host_kind,
        bindings,
        public_ui_imports,
    }
}
