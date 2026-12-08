//! Directory retries stay on one authorized read and never discover a newer baseline.
use crate::function_library_catalog::read_project_function_catalog;
use blueprint_editor::{FunctionPackageDocument, LibraryPackageSource};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    AuthorizedAssetEntry, ProjectAssetPage, ProjectAssetQuery, ProjectAuthorDocument,
    ProjectAuthorDocumentRequest, ProjectExplorerSnapshot, ProjectHistoryState, ProjectRevision,
    ProjectSessionErrorCode as Code, ProjectSessionFuture, ProjectSessionPortError as Error,
    ProjectSessionQueryPort, ProjectWorkingCopy,
};
use cell_storage::OperationContext;
use db::{ProjectManifest, ResourceCatalog};
use std::{cell::RefCell, collections::VecDeque};

fn error(code: Code) -> Error {
    Error::new(code, "catalog regression query", "injected read failure")
}

/// Only the two authorized query methods are available. In particular there is
/// no Session writer, mutable authority or trusted Catalog fallback in this fixture.
struct QueryPort {
    manifest: ProjectManifest,
    revision: ProjectRevision,
    metadata: AuthorizedAssetEntry,
    author: ProjectAuthorDocument,
    descriptor: FunctionPackageDocument,
    queries: RefCell<Vec<ProjectAssetQuery>>,
    reads: RefCell<Vec<(ProjectAuthorDocumentRequest, Option<u64>)>>,
    query_errors: RefCell<VecDeque<Code>>,
    read_errors: RefCell<VecDeque<Code>>,
    persistent_query_busy: bool,
    persistent_read_busy: bool,
}

impl QueryPort {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(783_900);
        let project = ids.generate();
        let asset = ids.generate();
        let exact = ids.generate();
        let revision = ProjectRevision::new(37);
        // This validates the actual archive and its static Rust SDK metadata.
        // It never creates an engine or invokes a guest export.
        let descriptor = FunctionPackageDocument::from_archive(include_bytes!(
            "../../../blueprint_function_wasm/fixtures/function-library-probe.cellfn"
        ))
        .unwrap();
        let bytes = blueprint_editor::encode_function_package_document(&descriptor).unwrap();
        Self {
            manifest: ProjectManifest::new(project, "Function catalog query regression"),
            revision,
            metadata: AuthorizedAssetEntry {
                asset,
                kind: blueprint_editor::function_package_kind(),
                display_name: "Probe".into(),
                relative_path: db::AssetPath::new("Probe.cellfunclib").unwrap(),
                saved_revision: Some(exact),
            },
            author: ProjectAuthorDocument {
                project,
                project_revision: revision,
                asset,
                saved_revision: Some(exact),
                references: Vec::new(),
                document: ProjectWorkingCopy {
                    domain: "cell.blueprint_function_package".into(),
                    revision: 0,
                    bytes: bytes.into(),
                    dirty: false,
                },
            },
            descriptor,
            queries: RefCell::new(Vec::new()),
            reads: RefCell::new(Vec::new()),
            query_errors: RefCell::new(VecDeque::new()),
            read_errors: RefCell::new(VecDeque::new()),
            persistent_query_busy: false,
            persistent_read_busy: false,
        }
    }
    fn source(&self) -> LibraryPackageSource {
        LibraryPackageSource {
            project: self.manifest.project_id.into_raw(),
            asset: self.metadata.asset.into_raw(),
            revision: self.metadata.saved_revision.unwrap().into_raw(),
        }
    }
    fn read(
        &self,
        context: OperationContext,
    ) -> Result<Vec<crate::function_library_catalog::ProjectFunctionPackage>, Error> {
        pollster::block_on(read_project_function_catalog(
            self,
            self.manifest.project_id,
            self.revision,
            context,
        ))
    }
    fn assert_original_requests(&self) {
        let queries = self.queries.borrow();
        for query in queries.iter() {
            assert_eq!(query.project, self.manifest.project_id);
            assert_eq!(query.expected_revision, Some(self.revision));
            assert_eq!(query.kinds, vec![blueprint_editor::function_package_kind()]);
            assert_eq!(query.limit, 16);
            assert_eq!(query.cursor, None);
            assert_eq!(
                query, &queries[0],
                "retry must preserve the entire captured query"
            );
        }
        let reads = self.reads.borrow();
        for (request, budget) in reads.iter() {
            assert_eq!(request.project, self.manifest.project_id);
            assert_eq!(request.asset, self.metadata.asset);
            assert_eq!(request.expected_project_revision, self.revision);
            assert_eq!(*budget, Some(request.max_bytes));
            assert_eq!(
                (request, budget),
                (&reads[0].0, &reads[0].1),
                "descriptor retry must preserve the source and budget"
            );
        }
    }
}

impl ProjectSessionQueryPort for QueryPort {
    fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }
    fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, Error> {
        Err(error(Code::Unsupported))
    }
    fn history_state(&self) -> Result<ProjectHistoryState, Error> {
        Err(error(Code::Unsupported))
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, Error> {
        Err(error(Code::Unsupported))
    }
    fn query_assets(&self, query: ProjectAssetQuery) -> ProjectSessionFuture<'_, ProjectAssetPage> {
        Box::pin(async move {
            self.queries.borrow_mut().push(query);
            if self.persistent_query_busy {
                return Err(error(Code::Busy));
            }
            if let Some(code) = self.query_errors.borrow_mut().pop_front() {
                return Err(error(code));
            }
            Ok(ProjectAssetPage {
                schema_version: cell_project::ASSET_QUERY_SCHEMA_VERSION,
                project: self.manifest.project_id,
                project_revision: self.revision,
                assets: vec![self.metadata.clone()],
                next_cursor: None,
            })
        })
    }
    fn read_author_document(
        &self,
        request: ProjectAuthorDocumentRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectAuthorDocument> {
        Box::pin(async move {
            self.reads.borrow_mut().push((request, context.byte_budget));
            if self.persistent_read_busy {
                return Err(error(Code::Busy));
            }
            if let Some(code) = self.read_errors.borrow_mut().pop_front() {
                return Err(error(code));
            }
            Ok(self.author.clone())
        })
    }
}

#[test]
fn first_query_and_first_descriptor_busy_retry_same_baseline_and_exact_source() {
    let port = QueryPort::new();
    port.query_errors.borrow_mut().push_back(Code::Busy);
    port.read_errors.borrow_mut().push_back(Code::Busy);
    let packages = port.read(OperationContext::default()).unwrap();
    assert_eq!(port.queries.borrow().len(), 2);
    assert_eq!(port.reads.borrow().len(), 2);
    port.assert_original_requests();
    assert_eq!(packages.len(), 1);
    assert_eq!(packages[0].source, port.source());
    assert_eq!(packages[0].descriptor, port.descriptor);
    assert_eq!(packages[0].relative_path, "Probe.cellfunclib");
    assert_eq!(
        packages[0].entries,
        port.descriptor.catalog_entries(port.source()).unwrap()
    );
    assert_eq!(packages[0].entries.len(), 7);
    assert!(
        packages[0]
            .entries
            .iter()
            .all(|entry| entry.package_source == Some(port.source()))
    );
    // Two Query calls, rather than a third after the descriptor's Busy, prove
    // that descriptor backoff does not replay the already completed directory.
}

#[test]
fn permission_denial_stops_before_descriptor_read_and_never_falls_back_to_catalog() {
    let port = QueryPort::new();
    port.query_errors
        .borrow_mut()
        .push_back(Code::PermissionDenied);
    assert_eq!(
        port.read(OperationContext::default()).unwrap_err().code(),
        Code::PermissionDenied
    );
    assert_eq!(port.queries.borrow().len(), 1);
    assert!(port.reads.borrow().is_empty());
    port.assert_original_requests();
}

#[test]
fn descriptor_permission_denial_is_not_retried_after_the_authorized_directory() {
    let port = QueryPort::new();
    port.read_errors
        .borrow_mut()
        .push_back(Code::PermissionDenied);
    assert_eq!(
        port.read(OperationContext::default()).unwrap_err().code(),
        Code::PermissionDenied
    );
    assert_eq!(port.queries.borrow().len(), 1);
    assert_eq!(port.reads.borrow().len(), 1);
    port.assert_original_requests();
}

#[test]
fn persistent_busy_has_one_bounded_retry_window_per_immutable_read() {
    let mut query_busy = QueryPort::new();
    query_busy.persistent_query_busy = true;
    assert_eq!(
        query_busy
            .read(OperationContext::default())
            .unwrap_err()
            .code(),
        Code::Busy
    );
    assert_eq!(
        query_busy.queries.borrow().len(),
        9,
        "initial read plus eight retries"
    );
    assert!(query_busy.reads.borrow().is_empty());
    query_busy.assert_original_requests();

    let mut descriptor_busy = QueryPort::new();
    descriptor_busy.persistent_read_busy = true;
    assert_eq!(
        descriptor_busy
            .read(OperationContext::default())
            .unwrap_err()
            .code(),
        Code::Busy
    );
    assert_eq!(
        descriptor_busy.queries.borrow().len(),
        1,
        "never replay the whole directory"
    );
    assert_eq!(descriptor_busy.reads.borrow().len(), 9);
    descriptor_busy.assert_original_requests();
}

#[test]
fn cancelled_catalog_context_performs_no_query_or_descriptor_read() {
    let port = QueryPort::new();
    let context = OperationContext::default();
    context.cancellation.cancel();
    assert_eq!(port.read(context).unwrap_err().code(), Code::Cancelled);
    assert!(port.queries.borrow().is_empty());
    assert!(port.reads.borrow().is_empty());
}
