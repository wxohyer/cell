//! Pure Project adapter. Auxiliary archive data is admitted only via sealed import.
use crate::function_package_document::*;
use cell_project::{
    ImportDocumentContext, ProjectCommandError, ProjectDocumentIdentityMap, ProjectDomainAdapter,
    ProjectDomainApplyResult, ProjectDomainRetainedOpenReport, ProjectDomainSchema,
    ProjectDomainWorkingState, ProjectErrorCode, ProjectImportBlobValidator,
};
use cell_semantics::{
    SemanticActionRequest, SemanticName, SemanticNode, SemanticOrigin, SemanticPath,
    SemanticProperty, SemanticRef, SemanticSnapshot, SemanticState, SemanticValue,
};
use db::{AssetId, AssetKind, BlobId, BlobReference};
use std::collections::{BTreeMap, BTreeSet};

#[path = "function_package_working_state.rs"]
mod working_state;

#[derive(Default)]
pub struct FunctionPackageProjectAdapter;
fn immutable() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::Unsupported,
        "function packages are immutable; import a complete verified archive",
    )
}
impl FunctionPackageProjectAdapter {
    fn prepare(
        &self,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<FunctionPackageDocument, ProjectCommandError> {
        if !self.supports(context.kind) || !context.bindings.is_empty() {
            return Err(invalid(
                "function package requires its exact asset kind and no external bindings",
            ));
        }
        let document = decode_function_package_document(bytes)?;
        let expected = document.blob_references();
        if expected.len() != context.blobs.len()
            || expected
                .iter()
                .any(|b| context.blobs.iter().filter(|actual| *actual == b).count() != 1)
        {
            return Err(invalid(
                "function package requires exactly its declared archive chunks",
            ));
        }
        Ok(document)
    }
}
impl ProjectDomainAdapter for FunctionPackageProjectAdapter {
    fn persistence_descriptor(&self) -> Option<cell_project::ProjectDomainPersistenceDescriptor> {
        Some(cell_project::ProjectDomainPersistenceDescriptor {
            canonical_codec: FUNCTION_PACKAGE_SCHEMA,
            canonical_version: 1,
            working_schema: working_state::SCHEMA,
            delta_version: 1,
            operations: &[],
            max_body_bytes: FUNCTION_PACKAGE_DOCUMENT_BYTES as u64,
            // The descriptor requires positive bounds. No delta producer or
            // decoder is registered; these bounds grant no mutation capability.
            max_delta_bytes: FUNCTION_PACKAGE_DOCUMENT_BYTES as u64,
            max_paired_diff_bytes: (FUNCTION_PACKAGE_DOCUMENT_BYTES as u64) * 2,
        })
    }
    fn working_state_schema(&self) -> Option<&str> {
        Some(working_state::SCHEMA)
    }
    fn conservative_working_state_open_budget(&self) -> bool {
        true
    }
    fn working_state_open_upper_bound(
        &self,
        _asset: AssetId,
        bytes: &[u8],
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<Option<cell_project::ProjectDomainWorkingStateOpenUpperBound>, ProjectCommandError>
    {
        working_state::opening_upper(bytes, budget).map(Some)
    }
    fn supports_retained_working_state_open(&self) -> bool {
        true
    }
    fn validate_retained_working_state_open_with_usage(
        &self,
        asset: AssetId,
        bytes: &[u8],
        retained: &dyn ProjectDomainWorkingState,
    ) -> Result<Option<ProjectDomainRetainedOpenReport>, ProjectCommandError> {
        let FunctionPackageProjectAdapter = self; // immutable unit configuration; new fields require review
        working_state::retained_open(
            asset,
            bytes,
            retained,
            self.persistence_descriptor()
                .ok_or_else(|| invalid("function package codec missing"))?,
        )
    }
    fn canonical_image_bytes(
        &self,
        _asset: AssetId,
        bytes: &[u8],
    ) -> Result<Vec<u8>, ProjectCommandError> {
        // The body is the domain descriptor, not the retained .cellfn archive.
        // Archive identities/roles stay intact and are validated independently.
        encode_function_package_document(&decode_function_package_document(bytes)?)
    }
    fn canonical_document_size_upper_bound(
        &self,
        source: &[u8],
        budget: &mut dyn cell_project::ProjectDomainPreparationBudget,
    ) -> Result<Option<usize>, ProjectCommandError> {
        working_state::canonical_upper(source, budget).map(Some)
    }
    fn open_working_state(
        &self,
        asset: AssetId,
        bytes: &[u8],
    ) -> Result<
        Option<std::sync::Arc<dyn cell_project::ProjectDomainWorkingState>>,
        ProjectCommandError,
    > {
        working_state::open(
            asset,
            bytes,
            self.persistence_descriptor()
                .ok_or_else(|| invalid("function package codec missing"))?,
        )
        .map(Some)
    }
    fn domain(&self) -> SemanticName {
        "cell.blueprint_function_package".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        kind == &function_package_kind()
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Err(immutable())
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Err(immutable())
    }
    fn operation_schema(&self) -> Result<ProjectDomainSchema, ProjectCommandError> {
        Ok(ProjectDomainSchema {
            schema_version: 1,
            domain: self.domain(),
            operations: vec![],
        })
    }
    fn query_snapshot_with_project(
        &self,
        project: db::ProjectId,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
    ) -> Result<SemanticSnapshot, ProjectCommandError> {
        let document = decode_function_package_document(bytes)?;
        let name = |value: &str| {
            value
                .parse::<SemanticName>()
                .expect("static package semantic name")
        };
        // The Project identity is part of the root address, not inferred from a
        // process-global catalog. A foreign-project scope cannot select this root.
        let path = format!("projects/{project}/package");
        let root = SemanticRef::document_path(
            name("blueprint.function_package"),
            asset.into_raw(),
            SemanticPath::new(path.clone()).expect("typed project identity forms a valid path"),
        );
        let readonly = |value| SemanticProperty {
            value,
            mutable: false,
            sensitive: false,
        };
        let properties = BTreeMap::from([
            (
                name("function_package.project"),
                readonly(SemanticValue::Reference(Box::new(SemanticRef::persistent(
                    name("project.project"),
                    project.into_raw(),
                )))),
            ),
            (
                name("function_package.asset"),
                readonly(SemanticValue::Reference(Box::new(SemanticRef::persistent(
                    name("project.asset"),
                    asset.into_raw(),
                )))),
            ),
            (
                name("function_package.library_id"),
                readonly(SemanticValue::Text(document.library.id)),
            ),
            (
                name("function_package.library_namespace"),
                readonly(SemanticValue::Text(document.library.namespace.to_string())),
            ),
            (
                name("function_package.library_version"),
                readonly(SemanticValue::Text(document.library.version)),
            ),
            (
                name("function_package.package_digest"),
                readonly(SemanticValue::Text(document.package_digest)),
            ),
            (
                name("function_package.archive_sha256"),
                readonly(SemanticValue::Text(document.archive_sha256)),
            ),
            (
                name("function_package.archive_bytes"),
                readonly(SemanticValue::Integer(document.archive_len as i64)),
            ),
            (
                name("function_package.module_count"),
                readonly(SemanticValue::Integer(document.modules.len() as i64)),
            ),
            (
                name("function_package.function_count"),
                readonly(SemanticValue::Integer(
                    document.library.functions.len() as i64
                )),
            ),
            (
                name("function_package.chunk_count"),
                readonly(SemanticValue::Integer(document.chunks.len() as i64)),
            ),
        ]);
        let mut snapshot = SemanticSnapshot::new(self.domain(), revision);
        snapshot.scope = Some(root.clone());
        // One summary node. Validated LibrarySpec text and fixed digest/count
        // fields bound the projection; no archive blocks or module bytes are read.
        snapshot.nodes.push(SemanticNode {
            reference: root,
            kind: name("blueprint.function_package"),
            label: document.library.name,
            description: Some(document.library.description),
            state: SemanticState {
                enabled: true,
                read_only: true,
                ..Default::default()
            },
            properties,
            relations: vec![],
            affordances: vec![],
            origin: Some(SemanticOrigin {
                source_kind: self.domain(),
                document: Some(asset.into_raw()),
                path: Some(path),
                span: None,
            }),
        });
        Ok(snapshot)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        decode_function_package_document(bytes).map(|_| ())
    }
    fn validate_content_only_commit(
        &self,
        _: &AssetKind,
        _: &[u8],
    ) -> Result<(), ProjectCommandError> {
        Err(immutable())
    }
    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        encode_function_package_document(&self.prepare(bytes, context)?)
    }
    fn prepare_package_document_with_identities(
        &self,
        _: AssetId,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
        _: &ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.prepare_import_document(bytes, context)
    }
    fn duplicate_document_with_identities(
        &self,
        _: AssetId,
        _: AssetId,
        bytes: &[u8],
        _: &ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        // Library namespace, callable IDs and all digests identify third-party content;
        // only the Project-owned resource identity is remapped by the caller.
        encode_function_package_document(&decode_function_package_document(bytes)?)
    }
    fn begin_import_blob_validation(
        &self,
        kind: &AssetKind,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Option<Box<dyn ProjectImportBlobValidator>>, ProjectCommandError> {
        if kind != context.kind {
            return Err(invalid("function package validator kind mismatch"));
        }
        let document = self.prepare(bytes, context)?;
        // Exact bounded coverage was checked before allocation.
        let archive = vec![0; document.archive_len as usize];
        Ok(Some(Box::new(ArchiveValidator {
            document,
            archive,
            seen: BTreeSet::new(),
        })))
    }
    fn validate_import_blob(
        &self,
        kind: &AssetKind,
        bytes: &[u8],
        role: &str,
        blob: &[u8],
    ) -> Result<(), ProjectCommandError> {
        if !self.supports(kind) {
            return Err(invalid("wrong function package kind"));
        }
        let document = decode_function_package_document(bytes)?;
        let chunk = document
            .chunks
            .iter()
            .find(|c| c.role == role)
            .ok_or_else(|| invalid("unexpected function package chunk role"))?;
        if chunk.len != blob.len() as u64 || chunk.blob != BlobId::for_bytes(blob) {
            return Err(invalid("function package chunk length or hash mismatch"));
        }
        Ok(())
    }
}
struct ArchiveValidator {
    document: FunctionPackageDocument,
    archive: Vec<u8>,
    seen: BTreeSet<String>,
}
impl ProjectImportBlobValidator for ArchiveValidator {
    fn push(&mut self, reference: &BlobReference, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        let chunk = self
            .document
            .chunks
            .iter()
            .find(|c| c.role == reference.role)
            .ok_or_else(|| invalid("unexpected archive chunk"))?;
        if chunk.blob != reference.blob
            || chunk.len != reference.len
            || bytes.len() as u64 != chunk.len
            || BlobId::for_bytes(bytes) != chunk.blob
            || !self.seen.insert(chunk.role.clone())
        {
            return Err(invalid("duplicate or mismatched archive chunk"));
        }
        let start = chunk.offset as usize;
        let end = start + chunk.len as usize;
        self.archive[start..end].copy_from_slice(bytes);
        Ok(())
    }
    fn finish(self: Box<Self>) -> Result<(), ProjectCommandError> {
        if self.seen.len() != self.document.chunks.len() {
            return Err(invalid("function package archive is missing chunks"));
        }
        self.document.validate_archive(&self.archive)
    }
}
