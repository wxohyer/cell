#![cfg(not(target_arch = "wasm32"))]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_storage::{AsyncStorage, MemoryStorage, OperationContext, StorageScheme, VirtualPath};
use db::{AssetKind, AssetPath, ResourceCatalog};
use std::{collections::BTreeMap, sync::Arc};

struct BytesAdapter;
impl ProjectDomainAdapter for BytesAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.bytes".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(b"empty".to_vec())
    }
    fn apply_action(
        &self,
        _: db::AssetId,
        bytes: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let mut bytes = bytes.to_vec();
        bytes.extend_from_slice(b" draft");
        Ok(ProjectDomainApplyResult {
            bytes,
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn duplicate_document_with_identities(
        &self,
        _: db::AssetId,
        _: db::AssetId,
        bytes: &[u8],
        _: &ProjectDocumentIdentityMap,
    ) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(bytes.to_vec())
    }
    fn validate_document(&self, bytes: &[u8]) -> Result<(), ProjectCommandError> {
        if bytes.starts_with(b"invalid") {
            Err(ProjectCommandError::new(
                ProjectErrorCode::AdapterFailure,
                "invalid test author image",
            ))
        } else {
            Ok(())
        }
    }
}
struct Fixture {
    session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    asset: db::AssetId,
}
impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(2000);
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(ids.generate(), "External files");
        for capability in [
            "asset.view",
            "project.resource.reconcile",
            "project.resource.import",
            "project.resource.create",
            "project.resource.rename",
            "project.resource.duplicate",
            "project.resource.delete",
            "project.resource.restore",
            "project.domain.edit",
            "project.domain.commit",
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
            SequenceIdGenerator::new(50_000),
            Default::default(),
        )
        .await
        .unwrap();
        session
            .register_domain_adapter(Arc::new(BytesAdapter))
            .unwrap();
        let command = ProjectCommand::ImportFiles {
            destination: ProjectEntryRef::Project {
                id: session.state().catalog.project_id,
            },
            files: vec![ProjectImportFile {
                name: "old.bin".into(),
                bytes: b"baseline".to_vec(),
            }],
        };
        let request = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "initial import".into(),
            merge_key: None,
            dry_run: false,
            command,
        };
        assert_eq!(
            session.execute(&request).await.status,
            ProjectCommandStatus::Applied
        );
        let asset = session
            .state()
            .catalog
            .asset_by_path(&AssetPath::new("old.bin").unwrap())
            .unwrap()
            .id;
        Self {
            session,
            principal,
            ids,
            asset,
        }
    }
    async fn command(&mut self, command: ProjectCommand) -> ProjectCommandResult {
        let request = ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "external regression".into(),
            merge_key: None,
            dry_run: false,
            command,
        };
        self.session.execute(&request).await
    }
    async fn applied(&mut self, command: ProjectCommand) {
        let result = self.command(command).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    }
    async fn edit(&mut self) {
        let request = cell_semantics::SemanticActionRequest {
            request_id: self.ids.generate(),
            target: cell_semantics::SemanticRef::persistent(
                "test.bytes".parse().unwrap(),
                self.asset.into_raw(),
            ),
            operation: "test.append".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: None,
            dry_run: false,
        };
        self.applied(ProjectCommand::ApplySemanticAction {
            asset: self.asset,
            request,
        })
        .await;
    }
    async fn write(&self, path: &str, bytes: &[u8]) {
        self.session
            .storage()
            .write_atomic_async(
                &VirtualPath::new(StorageScheme::Project, path).unwrap(),
                bytes,
                &OperationContext::default(),
            )
            .await
            .unwrap();
    }
    async fn read(&self, path: &str) -> Vec<u8> {
        self.session
            .storage()
            .read_async(
                &VirtualPath::new(StorageScheme::Project, path).unwrap(),
                &OperationContext::default(),
            )
            .await
            .unwrap()
    }
    async fn plan(&self, paths: &[&str]) -> ExternalChangePlan {
        self.session
            .prepare_external_changes(
                self.principal.clone(),
                &paths
                    .iter()
                    .map(|path| (*path).to_owned())
                    .collect::<Vec<_>>(),
            )
            .await
            .unwrap()
    }
    async fn resolve(&mut self, resolution: ExternalChangeResolution) {
        let plan = self.plan(&["Content/old.bin"]).await;
        let result = self
            .session
            .apply_external_changes(
                plan,
                &BTreeMap::from([("Content/old.bin".into(), resolution)]),
            )
            .await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    }
}

#[test]
fn external_update_preserves_identity_and_survives_history_rename_and_reopen() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let previous = f.session.state().catalog.assets[&f.asset].current_revision;
        f.write("Content/old.bin", b"external").await;
        f.resolve(ExternalChangeResolution::AcceptExternal).await;
        assert_ne!(
            f.session.state().catalog.assets[&f.asset].current_revision,
            previous
        );
        assert_eq!(
            f.session.state().working_copies[&f.asset].bytes.as_slice(),
            b"external"
        );
        f.applied(ProjectCommand::Undo).await;
        assert_eq!(f.read("Content/old.bin").await, b"baseline");
        f.applied(ProjectCommand::Redo).await;
        f.applied(ProjectCommand::RenameEntry {
            target: ProjectEntryRef::Asset { id: f.asset },
            name: "new.bin".into(),
        })
        .await;
        assert_eq!(f.read("Content/new.bin").await, b"external");
        let reopened = ProjectResourceSession::open(
            f.session.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(70_000),
            Default::default(),
        )
        .await
        .unwrap();
        assert_eq!(
            reopened.state().catalog.assets[&f.asset].path.as_str(),
            "new.bin"
        );
        assert_eq!(
            reopened.state().working_copies[&f.asset].bytes.as_slice(),
            b"external"
        );
    });
}

#[test]
fn dirty_conflict_requires_a_choice_and_preserves_each_selected_image() {
    pollster::block_on(async {
        for choice in 0..3 {
            let mut f = Fixture::new().await;
            f.edit().await;
            assert_eq!(
                f.session.state().working_copies[&f.asset].bytes.as_slice(),
                b"baseline draft"
            );
            f.write("Content/old.bin", b"external").await;
            let plan = f.plan(&["Content/old.bin"]).await;
            assert!(plan.entries()[0].dirty);
            let before = f.session.state().clone();
            let result = f
                .session
                .apply_external_changes(plan, &BTreeMap::new())
                .await;
            assert_eq!(result.status, ProjectCommandStatus::Rejected);
            assert_eq!(f.session.state(), &before);
            let resolution = match choice {
                0 => ExternalChangeResolution::AcceptExternal,
                1 => ExternalChangeResolution::KeepLocal,
                _ => ExternalChangeResolution::SaveLocalCopy {
                    destination: ProjectEntryRef::Folder {
                        path: AssetPath::new("Scenes").unwrap(),
                    },
                },
            };
            f.resolve(resolution).await;
            assert_eq!(
                f.read("Content/old.bin").await,
                if choice == 1 {
                    b"baseline draft".as_slice()
                } else {
                    b"external".as_slice()
                }
            );
            assert!(!f.session.state().working_copies[&f.asset].dirty);
            if choice == 2 {
                let copied = f
                    .session
                    .state()
                    .catalog
                    .assets
                    .values()
                    .find(|asset| asset.id != f.asset)
                    .unwrap();
                assert_eq!(
                    f.session.state().working_copies[&copied.id]
                        .bytes
                        .as_slice(),
                    b"baseline draft"
                );
                assert!(f.session.state().working_copies[&copied.id].dirty);
                assert_eq!(
                    f.read(&format!("Content/{}", copied.path.as_str())).await,
                    b"baseline"
                );
            }
            f.applied(ProjectCommand::Undo).await;
            assert_eq!(
                f.session.state().working_copies[&f.asset].bytes.as_slice(),
                b"baseline draft"
            );
            assert!(f.session.state().working_copies[&f.asset].dirty);
        }
    });
}

#[test]
fn unknown_and_deleted_paths_do_not_infer_identity_from_equal_bytes() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.session
            .storage()
            .remove_async(&VirtualPath::new(StorageScheme::Project, "Content/old.bin").unwrap())
            .await
            .unwrap();
        f.write("Content/moved.bin", b"baseline").await;
        let plan = f.plan(&["Content/old.bin", "Content/moved.bin"]).await;
        let added = plan
            .entries()
            .iter()
            .find(|entry| entry.kind == ExternalChangeKind::Added)
            .unwrap();
        assert_eq!(added.suspected_move_from, vec![f.asset]);
        let resolutions = plan
            .entries()
            .iter()
            .map(|entry| (entry.path.clone(), ExternalChangeResolution::AcceptExternal))
            .collect();
        let result = f.session.apply_external_changes(plan, &resolutions).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        assert!(
            f.session
                .state()
                .catalog
                .retired_assets
                .contains_key(&f.asset)
        );
        let new_id = f
            .session
            .state()
            .catalog
            .asset_by_path(&AssetPath::new("moved.bin").unwrap())
            .unwrap()
            .id;
        assert_ne!(new_id, f.asset);
        f.applied(ProjectCommand::Undo).await;
        assert!(f.session.state().catalog.assets.contains_key(&f.asset));
        assert_eq!(f.read("Content/old.bin").await, b"baseline");
    });
}

#[test]
fn invalid_and_stale_plans_preserve_author_bytes_and_head() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.write("Content/old.bin", b"invalid content").await;
        let plan = f.plan(&["Content/old.bin"]).await;
        assert!(plan.entries()[0].diagnostic.is_some());
        let before = f.read(".cell/HEAD.json").await;
        let resolution = BTreeMap::from([(
            "Content/old.bin".into(),
            ExternalChangeResolution::AcceptExternal,
        )]);
        let result = f.session.apply_external_changes(plan, &resolution).await;
        assert_eq!(result.status, ProjectCommandStatus::Rejected);
        assert_eq!(f.read(".cell/HEAD.json").await, before);
        assert_eq!(f.read("Content/old.bin").await, b"invalid content");
        f.write("Content/old.bin", b"first").await;
        let plan = f.plan(&["Content/old.bin"]).await;
        f.write("Content/old.bin", b"second").await;
        let result = f.session.apply_external_changes(plan, &resolution).await;
        assert_eq!(result.status, ProjectCommandStatus::Conflict);
        assert_eq!(f.read("Content/old.bin").await, b"second");
        assert_eq!(f.read(".cell/HEAD.json").await, before);
        // Direct resource callers also cannot overwrite unreceived Content by renaming it.
        let result = f
            .command(ProjectCommand::RenameEntry {
                target: ProjectEntryRef::Asset { id: f.asset },
                name: "lost.bin".into(),
            })
            .await;
        assert_ne!(result.status, ProjectCommandStatus::Applied);
        assert_eq!(f.read("Content/old.bin").await, b"second");
        assert_eq!(f.read(".cell/HEAD.json").await, before);
        assert!(!f.session.recovery_required());
        f.resolve(ExternalChangeResolution::AcceptExternal).await;
        assert_eq!(
            f.session.state().working_copies[&f.asset].bytes.as_slice(),
            b"second"
        );
    });
}

#[test]
fn editing_a_saved_asset_without_a_cached_working_copy_loads_its_baseline() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let publisher = publication::ProjectPublisher::new(f.session.into_storage());
        let (head, catalog, session) = publisher.load_state().await.unwrap().unwrap();
        let mut session: serde_json::Value = serde_json::from_slice(&session).unwrap();
        session["working_copies"] = serde_json::json!({});
        session["revision"] = (head.generation + 1).into();
        let ready = publisher
            .prepare(
                f.ids.generate(),
                Some(&head),
                head.generation + 1,
                &catalog,
                &serde_json::to_vec(&session).unwrap(),
                &[],
            )
            .await
            .unwrap();
        publisher.publish(ready).await.unwrap();
        f.session = ProjectResourceSession::open(
            publisher.into_storage(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(80_000),
            Default::default(),
        )
        .await
        .unwrap();
        assert!(f.session.state().working_copies.is_empty());
        f.session
            .register_domain_adapter(Arc::new(BytesAdapter))
            .unwrap();
        f.edit().await;
        assert_eq!(
            f.session.state().working_copies[&f.asset].bytes.as_slice(),
            b"baseline draft"
        );
        f.applied(ProjectCommand::Undo).await;
        assert!(f.session.state().working_copies.is_empty());
    });
}
