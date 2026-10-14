#![cfg(not(target_arch = "wasm32"))]

#[path = "support/import_graph.rs"]
mod graph_support;

use std::sync::{Arc, Mutex};

use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticName};
use cell_storage::{
    CancellationToken, MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath,
};
use db::{AssetId, AssetKind, BlobId, BlobReference, HistoryLimits, ResourceCatalog};
use graph_support::{BLOCK_BYTE, TestAdapter, TestDocument, candidate};

#[derive(Clone, Copy, Debug)]
enum Behavior {
    LegacyOnly,
    Accept,
    RejectFinish(usize),
    RejectPush,
    CancelPush,
}

#[derive(Default)]
struct Calls {
    identities: Vec<ImportAssetIdentity>,
    pushes: Vec<usize>,
    finishes: Vec<usize>,
    drops: Vec<usize>,
}

struct Adapter {
    legacy: TestAdapter,
    behavior: Behavior,
    calls: Arc<Mutex<Calls>>,
    cancellation: CancellationToken,
}

struct Validator {
    index: usize,
    expected: Vec<BlobReference>,
    seen: usize,
    behavior: Behavior,
    calls: Arc<Mutex<Calls>>,
    cancellation: CancellationToken,
}

fn rejected() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::InvalidRequest,
        "cross-block invariant rejected",
    )
}

impl Drop for Validator {
    fn drop(&mut self) {
        self.calls.lock().unwrap().drops.push(self.index);
    }
}

impl ProjectImportBlobValidator for Validator {
    fn push(&mut self, reference: &BlobReference, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        assert_eq!(self.expected.get(self.seen), Some(reference));
        assert_eq!(reference.blob, BlobId::for_bytes(bytes));
        assert_eq!(reference.len, bytes.len() as u64);
        self.seen += 1;
        self.calls.lock().unwrap().pushes.push(self.index);
        match self.behavior {
            Behavior::RejectPush => Err(rejected()),
            Behavior::CancelPush => {
                self.cancellation.cancel();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn finish(self: Box<Self>) -> Result<(), ProjectCommandError> {
        assert_eq!(self.seen, self.expected.len());
        self.calls.lock().unwrap().finishes.push(self.index);
        if matches!(self.behavior, Behavior::RejectFinish(index) if index == self.index) {
            return Err(rejected());
        }
        Ok(())
    }
}

impl ProjectDomainAdapter for Adapter {
    fn domain(&self) -> SemanticName {
        self.legacy.domain()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        self.legacy.supports(kind)
    }
    fn create_document(&self, asset: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        self.legacy.create_document(asset)
    }
    fn apply_action(
        &self,
        asset: AssetId,
        bytes: &[u8],
        revision: u64,
        request: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        self.legacy.apply_action(asset, bytes, revision, request)
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        self.legacy.validate_document(bytes)
    }
    fn prepare_import_document(
        &self,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.legacy.prepare_import_document(bytes, context)
    }
    fn prepare_package_document_with_identities(
        &self,
        source: AssetId,
        bytes: &[u8],
        context: &ImportDocumentContext<'_>,
        identities: &ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        self.legacy
            .prepare_package_document_with_identities(source, bytes, context, identities)
    }
    fn validate_import_blob(
        &self,
        kind: &AssetKind,
        document: &[u8],
        role: &str,
        bytes: &[u8],
    ) -> Result<(), ProjectCommandError> {
        self.legacy
            .validate_import_blob(kind, document, role, bytes)
    }
    fn begin_import_blob_validation(
        &self,
        kind: &AssetKind,
        document: &[u8],
        context: &ImportDocumentContext<'_>,
    ) -> Result<Option<Box<dyn ProjectImportBlobValidator>>, ProjectCommandError> {
        if matches!(self.behavior, Behavior::LegacyOnly) {
            // Exercise the real default hook, alongside the existing legacy validator.
            return self
                .legacy
                .begin_import_blob_validation(kind, document, context);
        }
        let canonical: TestDocument = serde_json::from_slice(document).unwrap();
        assert_eq!(canonical.asset, Some(context.identity.asset));
        assert_eq!(canonical.kind, *kind);
        assert_eq!(canonical.blobs, context.blobs);
        let mut calls = self.calls.lock().unwrap();
        let index = calls.identities.len();
        calls.identities.push(context.identity);
        Ok(Some(Box::new(Validator {
            index,
            expected: context.blobs.to_vec(),
            seen: 0,
            behavior: self.behavior,
            calls: self.calls.clone(),
            cancellation: self.cancellation.clone(),
        })))
    }
}

#[derive(Clone, Copy, Debug)]
enum Image {
    Candidate,
    SavedCurrent,
    Historical,
}

async fn verify(image: Image, behavior: Behavior, with_blob: bool) {
    let mut ids = SequenceIdGenerator::new(931_000);
    let principal = PrincipalContext::new(ids.generate());
    let mut catalog = ResourceCatalog::new(ids.generate(), "incremental validation");
    for capability in [
        "asset.view",
        "project.resource.import",
        "project.resource.create",
    ] {
        catalog
            .policies
            .insert(PolicyRule::new(
                ids.generate(),
                SubjectSelector::Principal(principal.principal()),
                capability.parse().unwrap(),
                db::project_scope(&catalog).unwrap(),
                Effect::Allow,
            ))
            .unwrap();
    }
    let mut session = ProjectResourceSession::create(
        MemoryStorage::default(),
        ProjectResourceState::new(catalog, Default::default()).unwrap(),
        ProjectAccessMode::Writable,
        ids.clone(),
        HistoryLimits::default(),
    )
    .await
    .unwrap();
    let context = OperationContext::default();
    let calls = Arc::new(Mutex::new(Calls::default()));
    let adapter = Arc::new(Adapter {
        legacy: TestAdapter::default(),
        behavior,
        calls: calls.clone(),
        cancellation: context.cancellation.clone(),
    });
    session.register_domain_adapter(adapter.clone()).unwrap();
    let run = session
        .begin_import(
            &principal,
            session.revision(),
            ImportBudget::default(),
            &context,
        )
        .await
        .unwrap();
    let mut node = candidate("image", AssetKind::Model);
    if with_blob {
        let blob = session
            .stage_import_blob(&run, &principal, &[BLOCK_BYTE; 32], &context)
            .await
            .unwrap();
        node.blobs.push(ImportCandidateBlob {
            role: "geometry/0".into(),
            blob,
        });
    }
    let seal = session
        .seal_import(&run, &principal, &context)
        .await
        .unwrap();
    let mut graph = ImportCandidateGraph::default();
    if !matches!(image, Image::Candidate) {
        let source_asset = ids.generate();
        let source_revision = ids.generate();
        let mut document = TestDocument::seed(AssetKind::Model);
        document.asset = Some(source_asset);
        document.blobs = node
            .blobs
            .iter()
            .map(|b| BlobReference {
                role: b.role.clone(),
                blob: b.blob.blob_id(),
                len: b.blob.len(),
            })
            .collect();
        node.document = document.bytes();
        if matches!(image, Image::Historical) {
            document.note = "older exact image".into();
        }
        let saved = document.bytes();
        graph.package_project = Some(ids.generate());
        graph.package_sources.insert(
            node.key.clone(),
            ImportAssetIdentity {
                asset: source_asset,
                revision: Some(source_revision),
            },
        );
        graph.package_saved_images.insert(
            node.key.clone(),
            vec![ImportPackageSavedImage {
                revision: source_revision,
                hash: BlobId::for_bytes(&saved),
                document: saved,
                blobs: node.blobs.clone(),
            }],
        );
    }
    graph.assets.push(node);
    let request = ProjectCommandRequest {
        command_id: ids.generate(),
        expected_revision: session.revision(),
        principal: principal.clone(),
        label: "validate image".into(),
        merge_key: None,
        dry_run: false,
        command: ProjectCommand::ImportResourceGraph {
            destination: ProjectEntryRef::Project {
                id: session.state().catalog.project_id,
            },
        },
    };
    let state = session.state().clone();
    let revision = session.revision();
    let history = session.history_state();
    let head_path = VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap();
    let head = session.storage().read(&head_path, &context).unwrap();
    let result = session
        .prepare_import_graph(&request, seal, graph, &context)
        .await;
    let error = match behavior {
        Behavior::RejectFinish(_) | Behavior::RejectPush => Some(ProjectErrorCode::InvalidRequest),
        Behavior::CancelPush => Some(ProjectErrorCode::Cancelled),
        _ => None,
    };
    match error {
        Some(code) => assert_eq!(
            result
                .err()
                .expect("validation must reject the complete import")
                .code,
            code
        ),
        None => assert!(result.is_ok(), "{:?}", result.err()),
    }
    // Preparation and every rejection leave all accepted author/publication state intact.
    assert_eq!(session.state(), &state);
    assert_eq!(session.revision(), revision);
    assert_eq!(session.history_state(), history);
    assert_eq!(
        session
            .storage()
            .read(&head_path, &OperationContext::default())
            .unwrap(),
        head
    );
    let calls = calls.lock().unwrap();
    let count = match behavior {
        Behavior::RejectFinish(0) | Behavior::RejectPush | Behavior::CancelPush => 1,
        Behavior::LegacyOnly => 0,
        _ if matches!(image, Image::Candidate) => 1,
        _ => 2,
    };
    assert_eq!(calls.identities.len(), count);
    assert_eq!(calls.drops, (0..count).collect::<Vec<_>>());
    let finishes = if matches!(behavior, Behavior::RejectPush | Behavior::CancelPush) {
        0
    } else {
        count
    };
    assert_eq!(calls.finishes, (0..finishes).collect::<Vec<_>>());
    assert_eq!(calls.pushes.len(), if with_blob { count } else { 0 });
    let legacy_count = if matches!(behavior, Behavior::LegacyOnly) {
        if matches!(image, Image::Candidate) {
            1
        } else {
            2
        }
    } else {
        count
    };
    assert_eq!(
        adapter.legacy.validated_roles.lock().unwrap().len(),
        if with_blob { legacy_count } else { 0 }
    );
    if count == 2 {
        assert_eq!(calls.identities[0].asset, calls.identities[1].asset);
        assert_eq!(
            calls.identities[0].revision == calls.identities[1].revision,
            matches!(image, Image::SavedCurrent)
        );
    }
    drop(calls);
    // Validation failure does not consume the run; clean-up remains available.
    session
        .cancel_import(&run, &principal, &OperationContext::default())
        .await
        .unwrap();
}

#[test]
fn old_per_block_hook_and_optional_validator_coexist_for_all_images() {
    pollster::block_on(async {
        for image in [Image::Candidate, Image::SavedCurrent, Image::Historical] {
            verify(image, Behavior::LegacyOnly, true).await;
            verify(image, Behavior::Accept, true).await;
        }
    });
}

#[test]
fn final_validation_rejects_candidates_history_and_saved_current_reuse_atomically() {
    pollster::block_on(async {
        verify(Image::Candidate, Behavior::RejectFinish(0), true).await;
        verify(Image::Historical, Behavior::RejectFinish(1), true).await;
        verify(Image::SavedCurrent, Behavior::RejectFinish(1), true).await;
        verify(Image::Candidate, Behavior::RejectFinish(0), false).await;
    });
}

#[test]
fn push_failure_and_cancellation_drop_unfinished_validation_state() {
    pollster::block_on(async {
        verify(Image::Candidate, Behavior::RejectPush, true).await;
        verify(Image::Candidate, Behavior::CancelPush, true).await;
    });
}
