//! HDR 参考收据测试夹具。

use super::*;
use cell_project::*;

struct ReadOnlyFullAdapter {
    inner: Arc<dyn ProjectDomainAdapter>,
    schema: &'static str,
    record: bool,
}
struct ReadOnlyFull {
    schema: &'static str,
    bytes: Vec<u8>,
    references: Vec<ProjectDomainAssetReference>,
}
fn readonly() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::Unsupported,
        "HDR receipt fixture is read-only",
    )
}
impl ProjectDomainWorkingState for ReadOnlyFull {
    fn schema(&self) -> &str {
        self.schema
    }
    fn encoded_size_upper_bound(&self) -> usize {
        self.bytes.len()
    }
    fn encode(&self) -> Vec<u8> {
        self.bytes.clone()
    }
    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &self.references
    }
    fn prepare_action(
        &self,
        _: AssetId,
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        Err(readonly())
    }
    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        Err(readonly())
    }
}
impl ProjectDomainAdapter for ReadOnlyFullAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        self.inner.domain()
    }
    fn supports(&self, kind: &db::AssetKind) -> bool {
        self.inner.supports(kind) && (self.record || *kind == db::AssetKind::Texture)
    }
    fn prepare_environment(
        &self,
        budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<(), ProjectCommandError> {
        self.inner.prepare_environment(budget)
    }
    fn persistence_descriptor(&self) -> Option<ProjectDomainPersistenceDescriptor> {
        Some(ProjectDomainPersistenceDescriptor {
            canonical_codec: self.schema,
            canonical_version: 1,
            working_schema: self.schema,
            delta_version: 1,
            operations: &[],
            max_body_bytes: cell_3d::asset::MAX_DESCRIPTOR_BYTES as u64,
            max_delta_bytes: cell_3d::asset::MAX_DESCRIPTOR_BYTES as u64,
            max_paired_diff_bytes: 2 * cell_3d::asset::MAX_DESCRIPTOR_BYTES as u64,
        })
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(self.schema)
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        Ok(ProjectDomainSchema {
            schema_version: 1,
            domain: self.inner.domain(),
            operations: vec![],
        })
    }
    fn canonical_image_bytes(
        &self,
        _: AssetId,
        bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.inner.validate_document(bytes)?;
        let result = if self.record {
            cell_3d::import_record::ImportRecord::decode(bytes)
                .and_then(|document| document.encode())
        } else {
            cell_3d::asset::AssetDocument::decode(bytes).and_then(|document| document.encode())
        };
        result.map_err(|error| {
            ProjectCommandError::new(ProjectErrorCode::InvalidRequest, error.to_string())
        })
    }
    fn canonical_document_size_upper_bound(
        &self,
        source: &[u8],
        budget: &mut dyn ProjectDomainPreparationBudget,
    ) -> Result<Option<usize>, ProjectCommandError> {
        budget.reserve(source.len() as u64, 0, 0)?;
        Ok(Some(cell_3d::asset::MAX_DESCRIPTOR_BYTES))
    }
    fn open_working_state(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<Option<Arc<dyn ProjectDomainWorkingState>>, ProjectCommandError> {
        let canonical = self.canonical_image_bytes(asset, bytes)?;
        let references = self.inner.referenced_assets(&canonical)?;
        Ok(Some(Arc::new(ReadOnlyFull {
            schema: self.schema,
            bytes: canonical,
            references,
        })))
    }
    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.inner.prepare_import_document(bytes, context)
    }
    fn begin_import_blob_validation(
        &self,
        kind: &db::AssetKind,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Option<Box<dyn ProjectImportBlobValidator>>, ProjectCommandError> {
        self.inner
            .begin_import_blob_validation(kind, bytes, context)
    }
    fn validate_import_blob(
        &self,
        kind: &db::AssetKind,
        document: &[u8],
        role: &str,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        self.inner.validate_import_blob(kind, document, role, bytes)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        self.inner.referenced_assets(bytes)
    }
    fn validates_relations(&self) -> bool {
        self.inner.validates_relations()
    }
    fn validates_relations_for_kind(&self, kind: &db::AssetKind) -> bool {
        self.inner.validates_relations_for_kind(kind)
    }
    fn validate_relations(
        &self,
        asset: AssetId,
        bytes: &[u8],
        descriptors: &ProjectDomainDescriptors,
    ) -> Result<ProjectDomainRelationCheck, ProjectCommandError> {
        self.inner.validate_document(bytes)?;
        let kind = if self.record {
            db::AssetKind::Custom(cell_3d::import_record::IMPORT_RECORD_KIND.into())
        } else {
            cell_3d::asset::AssetDocument::decode(bytes)
                .map_err(|error| {
                    ProjectCommandError::new(
                        ProjectErrorCode::InvalidRequest,
                        error.to_string(),
                    )
                })?
                .kind()
        };
        if !self.supports(&kind) {
            return Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidTarget,
                "HDR receipt descriptor kind differs",
            ));
        }
        // The exact-pin reader may ask directly about a Texture source.
        // Respect the formal adapter's kind scope: its relation callback
        // implements Material rules, which do not apply to this fixture.
        if self.inner.validates_relations_for_kind(&kind) {
            self.inner.validate_relations(asset, bytes, descriptors)
        } else {
            Ok(ProjectDomainRelationCheck::Complete)
        }
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.inner.validate_document(bytes)
    }
    fn validate_commit(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.inner.validate_commit(bytes)
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Err(readonly())
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Err(readonly())
    }
}
pub(super) fn configure(session: &ProjectSessionHandle) {
    for adapter in [
        ReadOnlyFullAdapter {
            inner: Arc::new(scene_editor::ThreeDResourceAdapter::new()),
            schema: "cell.qa.hdr.texture.full.v1",
            record: false,
        },
        ReadOnlyFullAdapter {
            inner: Arc::new(scene_editor::ImportRecordAdapter::new()),
            schema: "cell.qa.hdr.record.full.v1",
            record: true,
        },
    ] {
        session.configure_domain_adapter(Arc::new(adapter)).unwrap();
    }
}
