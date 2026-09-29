//! Project integration for canonical static 3D resource descriptions.

use std::collections::BTreeMap;

use cell_3d::asset::{
    AssetDocument, AssetError, AssetRef, MAX_ANIMATION_DESCRIPTOR_BYTES, MAX_DESCRIPTOR_BYTES,
    ResourceImportDraft,
};
use cell_project::{
    ImportDocumentContext, ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult,
    ProjectDomainAssetReference, ProjectErrorCode,
};
use cell_semantics::{SemanticActionRequest, SemanticName};
use db::{AssetId, AssetKind};

#[path = "resource_discovery.rs"]
mod discovery;

#[derive(Default)]
pub struct ThreeDResourceAdapter;

impl ThreeDResourceAdapter {
    pub fn new() -> Self {
        Self
    }

    fn decode_kind(
        bytes: &[u8],
        expected: &AssetKind,
    ) -> Result<AssetDocument, ProjectCommandError> {
        let document = AssetDocument::decode(bytes).map_err(asset_error)?;
        if document.kind() != *expected {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "3D resource description does not match its asset kind",
            ));
        }
        Ok(document)
    }
}

impl ProjectDomainAdapter for ThreeDResourceAdapter {
    fn minimum_document_epoch(&self, bytes: &[u8]) -> Result<u32, ProjectCommandError> {
        let document = AssetDocument::decode(bytes).map_err(asset_error)?;
        Ok(if document.schema_version >= 2 { 6 } else { 2 })
    }
    fn domain(&self) -> SemanticName {
        "cell.resource3d".parse().expect("built-in resource domain")
    }

    fn operation_schema(&self) -> Result<cell_project::ProjectDomainSchema, ProjectCommandError> {
        Ok(cell_project::ProjectDomainSchema {
            schema_version: cell_semantics::SEMANTIC_SCHEMA_VERSION,
            domain: self.domain(),
            operations: Vec::new(),
        })
    }
    fn query_snapshot(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<cell_semantics::SemanticSnapshot, ProjectCommandError> {
        discovery::snapshot(asset, bytes, revision)
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(
            kind,
            AssetKind::Model | AssetKind::Material | AssetKind::Texture | AssetKind::Animation
        )
    }

    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let descriptor_budget = if *context.kind == AssetKind::Animation {
            MAX_ANIMATION_DESCRIPTOR_BYTES
        } else {
            MAX_DESCRIPTOR_BYTES
        };
        if bytes.len() > descriptor_budget {
            return Err(asset_error(AssetError::Budget));
        }
        #[derive(serde::Deserialize)]
        struct Header {
            schema_id: String,
        }
        let header: Header = serde_json::from_slice(bytes).map_err(|e| asset_error(e.into()))?;
        let bindings = context
            .bindings
            .iter()
            .map(|(slot, r)| {
                (
                    slot.clone(),
                    AssetRef {
                        asset: r.asset,
                        revision: r.revision,
                    },
                )
            })
            .collect();
        let document = if header.schema_id == "cell.resource_import" {
            ResourceImportDraft::decode(bytes)
                .and_then(|draft| draft.resolve(&bindings))
                .map_err(asset_error)?
        } else {
            let mut document = Self::decode_kind(bytes, context.kind)?;
            for (slot, reference) in &bindings {
                document.bind(slot, *reference).map_err(asset_error)?;
            }
            document
        };
        if document.kind() != *context.kind {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "3D draft kind does not match candidate",
            ));
        }
        document
            .validate_blob_manifest(context.blobs)
            .map_err(asset_error)?;
        document.encode().map_err(asset_error)
    }

    fn validate_import_blob(
        &self,
        kind: &AssetKind,
        document: &[u8],
        role: &str,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        Self::decode_kind(document, kind)?
            .validate_blob(role, bytes)
            .map_err(asset_error)
    }

    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        Ok(AssetDocument::decode(bytes)
            .map_err(asset_error)?
            .references()
            .into_iter()
            .map(|(reference, kind)| ProjectDomainAssetReference {
                asset: reference.asset,
                expected_kind: Some(kind),
                pinned_revision: reference.revision,
            })
            .collect())
    }

    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Err(unsupported(
            "3D resources require a complete candidate graph import",
        ))
    }

    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Err(unsupported(
            "3D resource author actions are not implemented",
        ))
    }

    fn duplicate_document(
        &self,
        _: AssetId,
        _: AssetId,
        bytes: &[u8],
        assets: &BTreeMap<AssetId, AssetId>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document = AssetDocument::decode(bytes).map_err(asset_error)?;
        if document.references().iter().any(|(reference, _)| {
            reference.revision.is_some() && assets.contains_key(&reference.asset)
        }) {
            return Err(unsupported(
                "copying pinned 3D references requires an explicit revision identity mapping",
            ));
        }
        document.remap_assets(assets).map_err(asset_error)?;
        document.encode().map_err(asset_error)
    }

    fn duplicate_document_with_identities(
        &self,
        _: AssetId,
        _: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document = AssetDocument::decode(bytes).map_err(asset_error)?;
        crate::package_remap::asset_document_exact_resources(&mut document, identities)?;
        document.encode().map_err(asset_error)
    }

    fn prepare_package_document_with_identities(
        &self,
        _: AssetId,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document = Self::decode_kind(bytes, context.kind)?;
        if document
            .references()
            .iter()
            .any(|(reference, _)| !identities.assets.contains_key(&reference.asset))
        {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "resource package is missing a referenced asset",
            ));
        }
        crate::package_remap::asset_document_exact_resources(&mut document, identities)?;
        document
            .validate_blob_manifest(context.blobs)
            .map_err(asset_error)?;
        document.encode().map_err(asset_error)
    }

    fn prepare_package_document(
        &self,
        _: AssetId,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
        identities: &BTreeMap<AssetId, cell_project::ImportAssetIdentity>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document = Self::decode_kind(bytes, context.kind)?;
        let assets = identities
            .iter()
            .map(|(old, new)| (*old, new.asset))
            .collect();
        let remap = |reference: &mut AssetRef| {
            crate::package_remap::reference(reference, &assets, Some(identities))
        };
        match &mut document.data {
            cell_3d::asset::AssetData::Model(model) => {
                for slot in &mut model.material_slots {
                    if let Some(reference) = &mut slot.material {
                        remap(reference)?;
                    }
                }
            }
            cell_3d::asset::AssetData::Material(material) => {
                for binding in &mut material.textures {
                    remap(&mut binding.texture)?;
                }
            }
            cell_3d::asset::AssetData::Effect(effect) => {
                for resource in &mut effect.resources {
                    if let cell_3d::effects::EffectResourceSource::Asset(reference) =
                        &mut resource.source
                    {
                        remap(reference)?;
                    }
                }
            }
            cell_3d::asset::AssetData::Texture(_) | cell_3d::asset::AssetData::Animation(_) => {}
        }
        document
            .validate_blob_manifest(context.blobs)
            .map_err(asset_error)?;
        document.encode().map_err(asset_error)
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        AssetDocument::decode(bytes)
            .map(|_| ())
            .map_err(asset_error)
    }

    fn validate_commit(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.validate_document(bytes)
    }

    fn validate_content_only_commit(
        &self,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        let document = Self::decode_kind(bytes, kind)?;
        if !document.blobs().is_empty() {
            return Err(unsupported(
                "3D resources with data blocks require a complete candidate graph import",
            ));
        }
        Ok(())
    }
}

fn unsupported(message: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::Unsupported, message)
}

fn asset_error(error: AssetError) -> ProjectCommandError {
    let code = match &error {
        AssetError::Unsupported => ProjectErrorCode::Unsupported,
        AssetError::Budget => ProjectErrorCode::BudgetExceeded,
        AssetError::Invalid(_) | AssetError::Json(_) => ProjectErrorCode::InvalidRequest,
    };
    ProjectCommandError::new(code, error.to_string())
}
