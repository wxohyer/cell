use cell_3d::{
    asset::{AssetError, AssetRef},
    import_record::{HDR_TEXTURE_RECIPE, IMPORT_RECORD_KIND, ImportRecord, ImportRecordDraft},
};
use cell_project::{
    ImportDocumentContext, ProjectCommandError, ProjectDomainAdapter, ProjectDomainApplyResult,
    ProjectDomainAssetReference, ProjectErrorCode,
};
use cell_semantics::{SemanticActionRequest, SemanticName};
use db::{AssetId, AssetKind};

#[derive(Default)]
pub struct ImportRecordAdapter;
impl ImportRecordAdapter {
    pub fn new() -> Self {
        Self
    }
}
impl ProjectDomainAdapter for ImportRecordAdapter {
    fn packages_with_referenced_assets(&self, kind: &AssetKind) -> bool {
        // A Model's available animation clips are associated through this retained
        // baseline. Exporting that Model must retain the association and its outputs.
        *kind == AssetKind::Model
    }
    fn domain(&self) -> SemanticName {
        "cell.import_record".parse().expect("built-in domain")
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        matches!(kind, AssetKind::Custom(value) if value == IMPORT_RECORD_KIND)
    }
    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !self.supports(context.kind) {
            return Err(invalid("import record asset kind"));
        }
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
        let record = ImportRecordDraft::decode(bytes)
            .and_then(|draft| draft.resolve(&bindings))
            .map_err(domain_error)?;
        record
            .validate_blob_manifest(context.blobs)
            .map_err(domain_error)?;
        record.encode().map_err(domain_error)
    }
    fn validate_import_blob(
        &self,
        kind: &AssetKind,
        document: &[u8],
        role: &str,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        if !self.supports(kind) {
            return Err(invalid("import record asset kind"));
        }
        ImportRecord::decode(document)
            .and_then(|record| record.validate_blob(role, bytes))
            .map_err(domain_error)
    }

    fn validate_resolved_import_manifest(
        &self,
        kind: &AssetKind,
        document: &[u8],
        blobs: &[db::BlobReference],
    ) -> Result<(), ProjectCommandError> {
        if !self.supports(kind) {
            return Err(invalid("import record asset kind"));
        }
        ImportRecord::decode(document)
            .and_then(|record| record.validate_blob_manifest(blobs))
            .map_err(domain_error)
    }
    fn referenced_assets(
        &self,
        bytes: &[u8],
    ) -> Result<Vec<ProjectDomainAssetReference>, ProjectCommandError> {
        let record = ImportRecord::decode(bytes).map_err(domain_error)?;
        let expected_kind =
            (record.recipe.format == HDR_TEXTURE_RECIPE).then_some(AssetKind::Texture);
        Ok(record
            .references()
            .into_iter()
            .map(|r| ProjectDomainAssetReference {
                asset: r.asset,
                expected_kind: expected_kind.clone(),
                pinned_revision: r.revision,
            })
            .collect())
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Err(unsupported(
            "import records require a complete source conversion",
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
            "import records are replaced only by a validated import graph",
        ))
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        ImportRecord::decode(bytes)
            .map(|_| ())
            .map_err(domain_error)
    }
    fn duplicate_document_with_identities(
        &self,
        _: AssetId,
        _: AssetId,
        bytes: &[u8],
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        let mut record = ImportRecord::decode(bytes).map_err(domain_error)?;
        crate::package_remap::import_record_exact_resources(&mut record, identities)?;
        record.encode().map_err(domain_error)
    }

    fn prepare_package_document_with_identities(
        &self,
        _: AssetId,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
        identities: &cell_project::ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        if !self.supports(context.kind) {
            return Err(invalid("import record asset kind"));
        }
        let mut record = ImportRecord::decode(bytes).map_err(domain_error)?;
        if record
            .references()
            .iter()
            .any(|reference| !identities.assets.contains_key(&reference.asset))
        {
            return Err(invalid("package import baseline target is absent"));
        }
        crate::package_remap::import_record_exact_resources(&mut record, identities)?;
        record
            .validate_blob_manifest(context.blobs)
            .map_err(domain_error)?;
        record.encode().map_err(domain_error)
    }

    fn validate_content_only_commit(
        &self,
        kind: &AssetKind,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        if !self.supports(kind) {
            return Err(invalid("import record asset kind"));
        }
        self.validate_document(bytes)?;
        Err(unsupported(
            "import records must retain source blocks through a candidate graph",
        ))
    }
}
fn invalid(message: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
fn unsupported(message: &str) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::Unsupported, message)
}
fn domain_error(error: AssetError) -> ProjectCommandError {
    let code = match error {
        AssetError::Budget => ProjectErrorCode::BudgetExceeded,
        AssetError::Unsupported => ProjectErrorCode::Unsupported,
        _ => ProjectErrorCode::InvalidRequest,
    };
    ProjectCommandError::new(code, error.to_string())
}
