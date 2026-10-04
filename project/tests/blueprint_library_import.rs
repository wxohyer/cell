#![cfg(not(target_arch = "wasm32"))]
//! Extension ownership routes canonical files through the registered domain codec.
//! The domain stand-in checks the current envelope; real Library semantic validation is
//! exercised by the editor's zero-graph Library import/first-function integration regression.
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticName};
use cell_storage::{MemoryStorage, OperationContext, Storage, StorageScheme, VirtualPath};
use db::{AssetId, AssetKind, ResourceCatalog};
use std::{collections::BTreeMap, sync::Arc};
struct CurrentLibraryCodec;
impl ProjectDomainAdapter for CurrentLibraryCodec {
    fn domain(&self) -> SemanticName {
        "cell.blueprint_library".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Custom("blueprint_library".into())
    }
    fn create_document(&self, _: AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(current_library())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        let value: serde_json::Value = serde_json::from_slice(bytes).map_err(invalid)?;
        if value["format_generation"] != db::CELL_FORMAT_GENERATION
            || value["schema_id"] != "cell.blueprint_library"
            || value["schema_version"] != 1
            || !value["definition"]["graphs"].is_array()
        {
            return Err(invalid("not a current Library envelope"));
        }
        Ok(())
    }
    fn apply_action(
        &self,
        _: AssetId,
        _: &[u8],
        _: u64,
        _: &SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        Err(invalid("codec-only contract fixture"))
    }
}
fn invalid(value: impl std::fmt::Display) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, value.to_string())
}
fn current_library() -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({"format_generation":db::CELL_FORMAT_GENERATION,"schema_id":"cell.blueprint_library","schema_version":1,"definition":{"graphs":[]}})).unwrap()
}
type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
async fn fixture(register: bool) -> (Session, PrincipalContext, SequenceIdGenerator) {
    let mut ids = SequenceIdGenerator::new(66_731_000);
    let project = ids.generate();
    let principal = PrincipalContext::new(ids.generate());
    let mut catalog = ResourceCatalog::new(project, "Library import");
    for capability in [
        "project.resource.import",
        "project.resource.create",
        "project.resource.delete",
        "project.resource.restore",
        "asset.view",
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
    let mut session = Session::create(
        MemoryStorage::default(),
        ProjectResourceState::new(catalog, Default::default()).unwrap(),
        ProjectAccessMode::Writable,
        ids.clone(),
        Default::default(),
    )
    .await
    .unwrap();
    if register {
        session
            .register_domain_adapter(Arc::new(CurrentLibraryCodec))
            .unwrap();
    }
    (session, principal, ids)
}
async fn execute(
    session: &mut Session,
    principal: &PrincipalContext,
    ids: &mut SequenceIdGenerator,
    command: ProjectCommand,
) -> ProjectCommandResult {
    session
        .execute(&ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "Import current Library".into(),
            merge_key: None,
            dry_run: false,
            command,
        })
        .await
}
fn import(session: &Session, name: &str, bytes: Vec<u8>) -> ProjectCommand {
    ProjectCommand::ImportFiles {
        destination: ProjectEntryRef::Project {
            id: session.state().catalog.project_id,
        },
        files: vec![ProjectImportFile {
            name: name.into(),
            bytes,
        }],
    }
}
fn inventory(storage: &MemoryStorage) -> BTreeMap<String, Vec<u8>> {
    let mut queue = vec![VirtualPath::new(StorageScheme::Project, "").unwrap()];
    let mut files = BTreeMap::new();
    while let Some(root) = queue.pop() {
        for entry in storage.list(&root).unwrap() {
            if entry.is_directory {
                queue.push(entry.path);
            } else {
                files.insert(
                    entry.path.to_string(),
                    storage
                        .read(&entry.path, &OperationContext::default())
                        .unwrap(),
                );
            }
        }
    }
    files
}
#[test]
fn current_zero_graph_library_import_uses_domain_kind_one_history_and_preserves_bytes_after_reopen()
{
    pollster::block_on(async {
        let (mut session, principal, mut ids) = fixture(true).await;
        let before = session.revision();
        let bytes = current_library();
        let command = import(&session, "Empty.BLUEPRINT_LIBRARY", bytes.clone());
        let result = execute(&mut session, &principal, &mut ids, command).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert_eq!(session.revision().value(), before.value() + 1);
        let record = session
            .state()
            .catalog
            .assets
            .values()
            .next()
            .unwrap()
            .clone();
        assert_eq!(record.kind, AssetKind::Custom("blueprint_library".into()));
        assert!(result.diff.changes.iter().any(|change|matches!(change,ProjectChange::EntryCreated{entry} if matches!(&entry.kind,ProjectEntryKind::Asset{asset_kind} if asset_kind==&record.kind))));
        let read = |session: &Session| ProjectAuthorDocumentRequest {
            project: session.state().catalog.project_id,
            asset: record.id,
            expected_project_revision: session.revision(),
            max_bytes: 1024,
        };
        let document = session
            .read_author_document(&principal, &read(&session), &OperationContext::default())
            .await
            .unwrap();
        assert_eq!(document.document.domain, "cell.blueprint_library");
        assert_eq!(document.document.bytes.as_slice(), bytes);
        let undo = execute(&mut session, &principal, &mut ids, ProjectCommand::Undo).await;
        assert_eq!(undo.status, ProjectCommandStatus::Applied);
        assert!(session.state().catalog.assets.is_empty());
        let redo = execute(&mut session, &principal, &mut ids, ProjectCommand::Redo).await;
        assert_eq!(redo.status, ProjectCommandStatus::Applied);
        assert!(session.state().catalog.assets.contains_key(&record.id));
        let state = session.state().clone();
        let storage = session.into_storage();
        let mut reopened = Session::open(
            storage,
            ProjectAccessMode::ReadOnly,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        reopened
            .register_domain_adapter(Arc::new(CurrentLibraryCodec))
            .unwrap();
        assert_eq!(reopened.state(), &state);
        assert_eq!(
            reopened
                .read_author_document(&principal, &read(&reopened), &OperationContext::default())
                .await
                .unwrap()
                .document
                .bytes
                .as_slice(),
            bytes
        );
    });
}
#[test]
fn canonical_library_without_a_registered_codec_is_rejected_without_writes() {
    pollster::block_on(async {
        let (mut session, principal, mut ids) = fixture(false).await;
        let before = session.state().clone();
        let revision = session.revision();
        let history = session.history_state();
        let files = inventory(session.storage());
        let command = import(&session, "Empty.blueprint_library", current_library());
        let result = execute(&mut session, &principal, &mut ids, command).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Unsupported,
            "{result:?}"
        );
        assert_eq!(session.state(), &before);
        assert_eq!(session.revision(), revision);
        assert_eq!(session.history_state(), history);
        assert_eq!(inventory(session.storage()), files);
    });
}
#[test]
fn old_or_unknown_library_headers_reject_the_whole_batch_before_publication() {
    pollster::block_on(async {
        let (mut session, principal, mut ids) = fixture(true).await;
        for case in 0..3 {
            let mut value: serde_json::Value = serde_json::from_slice(&current_library()).unwrap();
            match case {
                0 => {
                    value.as_object_mut().unwrap().remove("format_generation");
                }
                1 => value["schema_version"] = 4.into(),
                2 => value["schema_id"] = "cell.blueprint".into(),
                _ => unreachable!(),
            };
            let before = session.state().clone();
            let revision = session.revision();
            let history = session.history_state();
            let files = inventory(session.storage());
            let command = ProjectCommand::ImportFiles {
                destination: ProjectEntryRef::Project {
                    id: before.catalog.project_id,
                },
                files: vec![
                    ProjectImportFile {
                        name: "Good.blueprint_library".into(),
                        bytes: current_library(),
                    },
                    ProjectImportFile {
                        name: "Old.blueprint_library".into(),
                        bytes: serde_json::to_vec(&value).unwrap(),
                    },
                ],
            };
            let result = execute(&mut session, &principal, &mut ids, command).await;
            assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
            assert_eq!(session.state(), &before);
            assert_eq!(session.revision(), revision);
            assert_eq!(session.history_state(), history);
            assert_eq!(inventory(session.storage()), files);
        }
    });
}
