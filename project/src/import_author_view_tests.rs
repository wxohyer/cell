//! Imported author domains are view metadata, never a rewrite of the accepted root.
use crate::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_semantics::{SemanticActionRequest, SemanticName};
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use db::{AssetId, AssetKind, HistoryLimits};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
// Core treats domain bytes as opaque. The real Blueprint codec stays in its owning crate.
const SOURCE: &[u8] = b"{ \"value\": \"imported author\" }\n";

struct ViewAdapter(AssetKind);

impl ProjectDomainAdapter for ViewAdapter {
    fn domain(&self) -> SemanticName {
        match self.0 {
            AssetKind::Blueprint => "cell.blueprint",
            _ => "cell.scene",
        }
        .parse()
        .unwrap()
    }

    fn supports(&self, kind: &AssetKind) -> bool {
        kind == &self.0
    }

    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(SOURCE.to_vec())
    }

    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "read-only import test adapter",
        ))
    }

    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if bytes == SOURCE {
            Ok(())
        } else {
            Err(ProjectCommandError::new(
                ProjectErrorCode::InvalidRequest,
                "unexpected imported test bytes",
            ))
        }
    }
}

struct Fixture {
    session: Session,
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    asset: AssetId,
}

impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(22_600_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = db::ResourceCatalog::new(project, "Imported author view");
        // ImportFiles creates catalog assets as well as importing their bytes.
        for capability in [
            "asset.view",
            "project.resource.import",
            "project.resource.create",
            "project.resource.rename",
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
        let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        let storage = MemoryStorage::default();
        let mut session = Session::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(22_700_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(ViewAdapter(AssetKind::Blueprint)))
            .unwrap();
        let request = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "Import actual author bytes".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::ImportFiles {
                destination: ProjectEntryRef::Project { id: project },
                files: vec![ProjectImportFile {
                    name: "Imported.bp".into(),
                    bytes: SOURCE.to_vec(),
                }],
            },
        };
        let accepted = session
            .accept_in_session(&ProjectSessionEditRequest {
                command: request,
                expected: session.edit_cursor(),
            })
            .await;
        assert_eq!(
            accepted.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            accepted.diagnostics
        );
        let asset = *session.state.catalog.assets.keys().next().unwrap();
        assert_eq!(
            session.state.catalog.assets[&asset].kind,
            AssetKind::Blueprint
        );
        assert_eq!(session.state.working_copies[&asset].domain, "cell.import");
        let request = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "Keep kind when renaming an imported asset".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::RenameEntry {
                target: ProjectEntryRef::Asset { id: asset },
                name: "LooksLikeScene.scene".into(),
            },
        };
        let renamed = session
            .accept_in_session(&ProjectSessionEditRequest {
                command: request,
                expected: session.edit_cursor(),
            })
            .await;
        assert_eq!(
            renamed.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            renamed.diagnostics
        );
        assert_eq!(
            session.state.catalog.assets[&asset].kind,
            AssetKind::Blueprint
        );
        assert_eq!(
            session.state.catalog.assets[&asset].path.as_str(),
            "LooksLikeScene.scene"
        );
        assert_eq!(session.state.working_copies[&asset].domain, "cell.import");
        Self {
            session,
            principal,
            ids,
            asset,
        }
    }

    fn image(&self, max_bytes: u64) -> Result<ProjectSessionAuthorImage, ProjectSessionPortError> {
        self.session.session_author_image(
            &self.principal,
            self.session.state.catalog.project_id,
            self.asset,
            self.session.revision(),
            self.session.edit_cursor(),
            max_bytes,
        )
    }

    async fn document(
        &self,
        max_bytes: u64,
    ) -> Result<ProjectAuthorDocument, ProjectSessionPortError> {
        self.session
            .read_author_document(
                &self.principal,
                &ProjectAuthorDocumentRequest {
                    project: self.session.state.catalog.project_id,
                    asset: self.asset,
                    expected_project_revision: self.session.revision(),
                    max_bytes,
                },
                &OperationContext::default(),
            )
            .await
    }

    fn root(&self) -> serde_json::Value {
        let (undo, redo) = self.session.history.entries_for_backup();
        let head = self
            .session
            .storage
            .read(
                &VirtualPath::new(StorageScheme::Project, publication::PROJECT_HEAD_PATH).unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        serde_json::json!({
            "state": self.session.state,
            "published_state": self.session.published_state,
            "revision": self.session.revision(),
            "cursor": self.session.edit_cursor(),
            "epoch": self.session.state_epoch,
            "saved": self.session.saved_through_seq(),
            "synced": self.session.recovery_synced_seq(),
            "undo": undo.iter().map(ProjectChangeSet::recovery_record).collect::<Vec<_>>(),
            "redo": redo.iter().map(ProjectChangeSet::recovery_record).collect::<Vec<_>>(),
            "head": head,
        })
    }
}

#[test]
fn imported_author_views_resolve_catalog_adapter_without_rewriting_authority() {
    pollster::block_on(async {
        let f = Fixture::new().await;
        let before = f.root();
        let source = f.session.state.working_copies[&f.asset].clone();
        let image = f.image(SOURCE.len() as u64).unwrap();
        assert_eq!(image.project, f.session.state.catalog.project_id);
        assert_eq!(image.asset, f.asset);
        assert_eq!(image.cursor, f.session.edit_cursor());
        assert_eq!(image.published_revision, f.session.revision());
        assert_eq!(image.document.domain, "cell.blueprint");
        assert!(image.document.bytes.ptr_eq(&source.bytes));
        assert_eq!(image.document.bytes.as_slice(), SOURCE);
        assert_eq!(image.document.revision, source.revision);
        assert_eq!(image.document.dirty, source.dirty);
        let document = f.document(SOURCE.len() as u64).await.unwrap();
        assert_eq!(document.project, image.project);
        assert_eq!(document.asset, f.asset);
        assert_eq!(document.project_revision, image.published_revision);
        assert_eq!(
            document.saved_revision,
            f.session.state.catalog.assets[&f.asset].current_revision
        );
        assert_eq!(document.document.domain, "cell.blueprint");
        assert_eq!(document.document.bytes.as_slice(), SOURCE);
        assert_eq!(document.document.revision, source.revision);
        assert_eq!(document.document.dirty, source.dirty);
        assert!(document.references.is_empty());
        assert_eq!(
            f.session.state.working_copies[&f.asset].domain,
            "cell.import"
        );
        assert!(
            f.session.state.working_copies[&f.asset]
                .bytes
                .ptr_eq(&source.bytes)
        );
        assert_eq!(f.root(), before);
    });
}

#[test]
fn imported_author_views_require_a_matching_registered_adapter() {
    pollster::block_on(async {
        for unrelated_adapter in [false, true] {
            let mut f = Fixture::new().await;
            f.session.domain_adapters.clear();
            if unrelated_adapter {
                f.session
                    .register_domain_adapter(Arc::new(ViewAdapter(AssetKind::Scene)))
                    .unwrap();
            }
            let before = f.root();
            assert_eq!(
                f.image(SOURCE.len() as u64).unwrap_err().code(),
                ProjectSessionErrorCode::Unsupported
            );
            assert_eq!(
                f.document(SOURCE.len() as u64).await.unwrap_err().code(),
                ProjectSessionErrorCode::Unsupported
            );
            assert_eq!(
                f.session.state.working_copies[&f.asset].domain,
                "cell.import"
            );
            assert_eq!(f.root(), before);
        }
    });
}

#[test]
fn imported_author_views_keep_identity_authorization_and_byte_budgets() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let before = f.root();
        let project = f.session.state.catalog.project_id;
        let revision = f.session.revision();
        let cursor = f.session.edit_cursor();
        let foreign_project = f.ids.generate();
        let foreign_principal = PrincipalContext::new(f.ids.generate());
        let budget = SOURCE.len() as u64;
        assert_eq!(
            f.session
                .session_author_image(
                    &f.principal,
                    foreign_project,
                    f.asset,
                    revision,
                    cursor,
                    budget,
                )
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::InvalidTarget
        );
        assert_eq!(
            f.session
                .session_author_image(
                    &f.principal,
                    project,
                    f.asset,
                    revision,
                    ProjectEditCursor {
                        seq: cursor.seq + 1,
                        ..cursor
                    },
                    budget,
                )
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::RevisionConflict
        );
        assert_eq!(
            f.session
                .session_author_image(
                    &foreign_principal,
                    project,
                    f.asset,
                    revision,
                    cursor,
                    budget,
                )
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::PermissionDenied
        );
        assert_eq!(
            f.image(budget - 1).unwrap_err().code(),
            ProjectSessionErrorCode::BudgetExceeded
        );
        assert_eq!(
            f.document(budget - 1).await.unwrap_err().code(),
            ProjectSessionErrorCode::BudgetExceeded
        );
        assert_eq!(
            f.session
                .read_author_document(
                    &foreign_principal,
                    &ProjectAuthorDocumentRequest {
                        project,
                        asset: f.asset,
                        expected_project_revision: revision,
                        max_bytes: budget,
                    },
                    &OperationContext::default(),
                )
                .await
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::PermissionDenied
        );
        assert_eq!(f.root(), before);
    });
}

struct LazyBody(Arc<AtomicUsize>);

impl ProjectDomainWorkingState for LazyBody {
    fn schema(&self) -> &str {
        "test.import_author_view.warm"
    }

    fn encoded_size_upper_bound(&self) -> usize {
        SOURCE.len()
    }

    fn prepare_action(
        &self,
        _: AssetId,
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<Option<ProjectDomainDeltaResult>, ProjectCommandError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "unused action",
        ))
    }

    fn transition(
        &self,
        _: &serde_json::Value,
        _: bool,
    ) -> Result<Arc<dyn ProjectDomainWorkingState>, ProjectCommandError> {
        Err(ProjectCommandError::new(
            ProjectErrorCode::Unsupported,
            "unused delta",
        ))
    }

    fn encode(&self) -> Vec<u8> {
        self.0.fetch_add(1, Ordering::SeqCst);
        SOURCE.to_vec()
    }

    fn referenced_assets(&self) -> &[ProjectDomainAssetReference] {
        &[]
    }
}

#[test]
fn warm_author_image_keeps_its_lazy_body_without_invoking_the_codec() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let encodes = Arc::new(AtomicUsize::new(0));
        let body = ProjectDocumentBytes::from_working_state(Arc::new(LazyBody(encodes.clone())));
        let copy = f.session.state.working_copies.get_mut(&f.asset).unwrap();
        copy.domain = "cell.blueprint".into();
        copy.bytes = body.clone();
        let author_revision = copy.revision;
        let dirty = copy.dirty;
        let revision = f.session.revision();
        let cursor = f.session.edit_cursor();
        let history = f.session.history_state();
        let head = f
            .session
            .storage
            .read(
                &VirtualPath::new(StorageScheme::Project, publication::PROJECT_HEAD_PATH).unwrap(),
                &OperationContext::default(),
            )
            .unwrap();
        let image = f.image(SOURCE.len() as u64).unwrap();
        assert_eq!(image.document.domain, "cell.blueprint");
        assert!(image.document.bytes.ptr_eq(&body));
        assert!(image.document.bytes.working_state().is_some());
        assert!(!image.document.bytes.is_materialized());
        assert_eq!(image.document.revision, author_revision);
        assert_eq!(image.document.dirty, dirty);
        assert_eq!(
            f.image(SOURCE.len() as u64 - 1).unwrap_err().code(),
            ProjectSessionErrorCode::BudgetExceeded
        );
        assert!(!body.is_materialized());
        assert_eq!(encodes.load(Ordering::SeqCst), 0);
        assert_eq!(f.session.revision(), revision);
        assert_eq!(f.session.edit_cursor(), cursor);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(
            f.session
                .storage
                .read(
                    &VirtualPath::new(StorageScheme::Project, publication::PROJECT_HEAD_PATH)
                        .unwrap(),
                    &OperationContext::default(),
                )
                .unwrap(),
            head
        );
    });
}
