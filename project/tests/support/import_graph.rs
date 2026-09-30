//! Synthetic author format for testing the project import protocol on every host.
//! This is deliberately independent of the production Model/Material/Texture formats.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use cell_project::{
    CandidateAssetKey, ImportAssetIdentity, ImportAssetTarget, ImportCandidateAsset,
    ImportCandidateBlob, ImportCandidateGraph, ImportDocumentContext, ProjectCommandError,
    ProjectDomainAdapter, ProjectDomainApplyResult, ProjectDomainAssetReference, ProjectErrorCode,
    StagedBlob,
};
use cell_semantics::{SemanticActionRequest, SemanticName};
use db::{AssetId, AssetKind, AssetPath, BlobId, BlobReference};
use serde::{Deserialize, Serialize};

pub const BLOCK_BYTE: u8 = 42;
pub const DOMAIN: &str = "test.import_graph";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestDocument {
    pub kind: AssetKind,
    #[serde(default)]
    pub asset: Option<AssetId>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub blobs: Vec<BlobReference>,
    #[serde(default)]
    pub bindings: BTreeMap<String, ImportAssetIdentity>,
    /// Already resolved author references need no import-local binding slot.
    #[serde(default)]
    pub direct_assets: Vec<AssetId>,
}

impl TestDocument {
    pub fn seed(kind: AssetKind) -> Self {
        Self {
            kind,
            asset: None,
            note: "small author descriptor".into(),
            blobs: vec![],
            bindings: BTreeMap::new(),
            direct_assets: vec![],
        }
    }

    pub fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap()
    }
}

fn invalid(message: impl ToString) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message.to_string())
}

#[derive(Default)]
pub struct TestAdapter {
    pub validated_roles: Mutex<Vec<(AssetId, String, BlobId)>>,
    pub package_owner: bool,
    pub self_reference: bool,
}

pub fn adapter() -> Arc<TestAdapter> {
    Arc::new(TestAdapter::default())
}

fn expected_kind(slot: &str) -> Result<Option<AssetKind>, ProjectCommandError> {
    match slot {
        "material" => Ok(Some(AssetKind::Material)),
        "texture" => Ok(Some(AssetKind::Texture)),
        "model" => Ok(Some(AssetKind::Model)),
        "link" => Ok(None),
        _ => Err(invalid("unknown test import binding slot")),
    }
}

fn valid_role(kind: &AssetKind, role: &str) -> bool {
    matches!(
        (kind, role),
        (AssetKind::Model, "geometry/0") | (AssetKind::Texture, "pixels/0")
    )
}

impl ProjectDomainAdapter for TestAdapter {
    fn packages_with_referenced_assets(&self, kind: &AssetKind) -> bool {
        self.package_owner && *kind == AssetKind::Model
    }
    fn prepare_package_document(
        &self,
        _: AssetId,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
        assets: &BTreeMap<AssetId, ImportAssetIdentity>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document: TestDocument = serde_json::from_slice(bytes).map_err(invalid)?;
        document.asset = Some(context.identity.asset);
        for reference in document.bindings.values_mut() {
            let pinned = reference.revision.is_some();
            *reference = *assets
                .get(&reference.asset)
                .ok_or_else(|| invalid("missing package mapping"))?;
            if !pinned {
                reference.revision = None;
            }
        }
        for reference in &mut document.direct_assets {
            *reference = assets
                .get(reference)
                .ok_or_else(|| invalid("missing package mapping"))?
                .asset;
        }
        Ok(document.bytes())
    }
    fn domain(&self) -> SemanticName {
        DOMAIN.parse().unwrap()
    }

    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(
            kind,
            AssetKind::Model | AssetKind::Material | AssetKind::Texture
        ) || matches!(kind, AssetKind::Custom(value) if value == "source-map")
    }

    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document: TestDocument = serde_json::from_slice(bytes).map_err(invalid)?;
        if document.kind != *context.kind || document.note == "invalid" {
            return Err(invalid("invalid test import descriptor"));
        }
        for slot in context.bindings.keys() {
            expected_kind(slot)?;
        }
        if context
            .blobs
            .iter()
            .any(|blob| !valid_role(context.kind, &blob.role))
        {
            return Err(invalid("unknown test import blob role"));
        }
        document.asset = Some(context.identity.asset);
        document.blobs = context.blobs.to_vec();
        document.bindings = context.bindings.clone();
        Ok(document.bytes())
    }

    fn validate_import_blob(
        &self,
        kind: &AssetKind,
        document: &[u8],
        role: &str,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        let document: TestDocument = serde_json::from_slice(document).map_err(invalid)?;
        let blob = document
            .blobs
            .iter()
            .find(|blob| blob.role == role)
            .ok_or_else(|| invalid("blob is absent from its author descriptor"))?;
        if !valid_role(kind, role)
            || bytes.len() as u64 != blob.len
            || BlobId::for_bytes(bytes) != blob.blob
            || bytes.iter().any(|byte| *byte != BLOCK_BYTE)
        {
            return Err(invalid("invalid test data block layout"));
        }
        self.validated_roles.lock().unwrap().push((
            document
                .asset
                .ok_or_else(|| invalid("missing author identity"))?,
            role.to_owned(),
            blob.blob,
        ));
        Ok(())
    }

    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        let document: TestDocument = serde_json::from_slice(bytes).map_err(invalid)?;
        let mut references = document
            .bindings
            .iter()
            .map(|(slot, identity)| {
                Ok(ProjectDomainAssetReference {
                    asset: identity.asset,
                    expected_kind: expected_kind(slot)?,
                    pinned_revision: identity.revision,
                })
            })
            .collect::<Result<Vec<_>, ProjectCommandError>>()?;
        references.extend(document.direct_assets.into_iter().map(|asset| {
            ProjectDomainAssetReference {
                asset,
                expected_kind: None,
                pinned_revision: None,
            }
        }));
        Ok(references)
    }

    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        let mut document = TestDocument::seed(AssetKind::Material);
        document.asset = Some(asset);
        if self.self_reference {
            document.direct_assets.push(asset);
        }
        Ok(document.bytes())
    }

    fn apply_action(
        &self,
        _asset: AssetId,
        _bytes: &[u8],
        _revision: u64,
        _request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "test import adapter has no editor",
        ))
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        let document: TestDocument = serde_json::from_slice(bytes).map_err(invalid)?;
        if document.asset.is_none() || !self.supports(&document.kind) || document.note == "invalid"
        {
            return Err(invalid("invalid canonical test document"));
        }
        Ok(())
    }
}

pub fn key(value: &str) -> CandidateAssetKey {
    CandidateAssetKey::new(value).unwrap()
}

pub fn candidate(name: &str, kind: AssetKind) -> ImportCandidateAsset {
    ImportCandidateAsset {
        key: key(name),
        kind: kind.clone(),
        path: AssetPath::new(format!("Imported/{name}.celltest")).unwrap(),
        display_name: name.into(),
        tags: Default::default(),
        document: TestDocument::seed(kind).bytes(),
        blobs: vec![],
        bindings: BTreeMap::new(),
    }
}

/// SourceMap -> Model -> Material -> Texture; Model and Texture share one data block.
/// Ordering intentionally puts dependents before their dependencies.
pub fn graph(blob: StagedBlob) -> ImportCandidateGraph {
    let mut source = candidate("source", AssetKind::Custom("source-map".into()));
    let mut model = candidate("model", AssetKind::Model);
    let mut material = candidate("material", AssetKind::Material);
    let mut texture = candidate("texture", AssetKind::Texture);
    source.bindings.insert(
        "model".into(),
        ImportAssetTarget::Candidate {
            key: key("model"),
            pinned: true,
        },
    );
    model.bindings.insert(
        "material".into(),
        ImportAssetTarget::candidate(key("material")),
    );
    material.bindings.insert(
        "texture".into(),
        ImportAssetTarget::Candidate {
            key: key("texture"),
            pinned: true,
        },
    );
    model.blobs.push(ImportCandidateBlob {
        role: "geometry/0".into(),
        blob: blob.clone(),
    });
    texture.blobs.push(ImportCandidateBlob {
        role: "pixels/0".into(),
        blob,
    });
    ImportCandidateGraph {
        assets: vec![source, model, material, texture],
        ..Default::default()
    }
}
