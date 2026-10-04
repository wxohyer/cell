#![cfg(not(target_arch = "wasm32"))]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, ScopePath, SubjectSelector};
use cell_project::*;
use cell_storage::MemoryStorage;
use db::{AssetKind, AssetPath, AssetRecord, ResourceCatalog};

#[test]
fn project_allow_does_not_override_an_asset_deny() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::default();
        let project = ids.generate();
        let asset: db::AssetId = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "ACL");
        let scope: ScopePath = format!("project/{project}").parse().unwrap();
        for (scope, effect) in [
            (scope.clone(), Effect::Allow),
            (
                scope
                    .child("asset")
                    .unwrap()
                    .child(asset.to_string())
                    .unwrap(),
                Effect::Deny,
            ),
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    "project.resource.rename".parse().unwrap(),
                    scope,
                    effect,
                ))
                .unwrap();
        }
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            AssetRecord {
                id: asset,
                kind: AssetKind::Binary,
                path: AssetPath::new("old.txt").unwrap(),
                display_name: "old".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        let state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        let mut session = ProjectResourceSession::create(
            MemoryStorage::default(),
            state.clone(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(100_000),
            Default::default(),
        )
        .await
        .unwrap();
        let request = ProjectCommandRequest {
            command_id: ids.generate(),
            expected_revision: session.revision(),
            principal,
            label: "rename denied asset".into(),
            merge_key: None,
            dry_run: false,
            command: ProjectCommand::RenameEntry {
                target: ProjectEntryRef::Asset { id: asset },
                name: "new.txt".into(),
            },
        };
        let result = session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Rejected);
        assert_eq!(
            result.diagnostics[0].code,
            ProjectErrorCode::PermissionDenied
        );
        assert_eq!(session.state(), &state);
        assert_eq!(session.revision(), ProjectRevision::INITIAL);
        assert!(!session.history_state().can_undo);
    });
}

struct Fixture {
    ids: SequenceIdGenerator,
    principal: PrincipalContext,
    session: ProjectResourceSession<MemoryStorage, SequenceIdGenerator>,
    assets: Vec<db::AssetId>,
}
impl Fixture {
    async fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(2000);
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(ids.generate(), "Scoped authorization");
        let assets: Vec<db::AssetId> = (0..2).map(|_| ids.generate()).collect();
        for (index, id) in assets.iter().enumerate() {
            catalog.assets.insert(
                *id,
                AssetRecord {
                    id: *id,
                    kind: AssetKind::Binary,
                    path: AssetPath::new(format!("{index}.bin")).unwrap(),
                    display_name: index.to_string(),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: chrono::Utc::now(),
                    updated_at: chrono::Utc::now(),
                },
            );
        }
        let session = ProjectResourceSession::create(
            MemoryStorage::default(),
            ProjectResourceState::new(catalog, Default::default()).unwrap(),
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(5000),
            Default::default(),
        )
        .await
        .unwrap();
        Self {
            ids,
            principal,
            session,
            assets,
        }
    }
    async fn policies(&mut self, rules: &[(&str, Option<db::AssetId>, Effect)]) {
        let mut policies = cell_permission::PolicySet::default();
        for (capability, asset, effect) in rules {
            let scope = match asset {
                Some(id) => db::asset_scope(&self.session.state().catalog, *id).unwrap(),
                None => db::project_scope(&self.session.state().catalog).unwrap(),
            };
            policies
                .insert(PolicyRule::new(
                    self.ids.generate(),
                    SubjectSelector::Principal(self.principal.principal()),
                    capability.parse().unwrap(),
                    scope,
                    *effect,
                ))
                .unwrap();
        }
        self.session
            .replace_policies_from_trusted_host(policies)
            .await
            .unwrap();
    }
    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "ACL regression".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    async fn rejected(&mut self, command: ProjectCommand) {
        use cell_storage::AsyncStorage;
        let request = self.request(command);
        let before = self.session.state().clone();
        let revision = self.session.revision();
        let history = self.session.history_state();
        let head = self
            .session
            .storage()
            .read_async(
                &cell_storage::VirtualPath::new(
                    cell_storage::StorageScheme::Project,
                    ".cell/HEAD.json",
                )
                .unwrap(),
                &cell_storage::OperationContext::default(),
            )
            .await
            .unwrap();
        let result = self.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Rejected, "{result:?}");
        assert_eq!(
            result.diagnostics[0].code,
            ProjectErrorCode::PermissionDenied
        );
        assert_eq!(self.session.state(), &before);
        assert_eq!(self.session.revision(), revision);
        assert_eq!(self.session.history_state(), history);
        assert_eq!(
            self.session
                .storage()
                .read_async(
                    &cell_storage::VirtualPath::new(
                        cell_storage::StorageScheme::Project,
                        ".cell/HEAD.json"
                    )
                    .unwrap(),
                    &cell_storage::OperationContext::default()
                )
                .await
                .unwrap(),
            head
        );
    }
    async fn applied(&mut self, command: ProjectCommand) {
        let request = self.request(command);
        let result = self.session.execute(&request).await;
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
    }
}

#[test]
fn batch_denial_is_atomic_in_preview_and_apply() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.policies(&[
            ("project.resource.move", None, Effect::Allow),
            ("project.resource.move", Some(f.assets[1]), Effect::Deny),
        ])
        .await;
        let command = ProjectCommand::MoveEntries {
            targets: f
                .assets
                .iter()
                .map(|id| ProjectEntryRef::Asset { id: *id })
                .collect(),
            destination: ProjectEntryRef::Folder {
                path: AssetPath::new("Scenes").unwrap(),
            },
        };
        let request = f.request(command.clone());
        assert_eq!(
            f.session.prepare(&request).await.unwrap_err().code,
            ProjectErrorCode::PermissionDenied
        );
        f.rejected(command).await;
    });
}

#[test]
fn history_uses_current_policy_and_reverse_effect() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.policies(&[("project.resource.create", None, Effect::Allow)])
            .await;
        f.applied(ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project {
                id: f.session.state().catalog.project_id,
            },
            name: "created.bin".into(),
            kind: AssetKind::Binary,
        })
        .await;
        let created = f
            .session
            .state()
            .catalog
            .asset_by_path(&AssetPath::new("created.bin").unwrap())
            .unwrap()
            .id;
        f.rejected(ProjectCommand::Undo).await;
        f.policies(&[
            ("project.resource.delete", None, Effect::Allow),
            ("project.resource.delete", Some(created), Effect::Deny),
        ])
        .await;
        f.rejected(ProjectCommand::Undo).await;
        f.policies(&[("project.resource.delete", None, Effect::Allow)])
            .await;
        f.applied(ProjectCommand::Undo).await;
        f.rejected(ProjectCommand::Redo).await;
        f.policies(&[("project.resource.restore", None, Effect::Allow)])
            .await;
        f.applied(ProjectCommand::Redo).await;
        assert!(f.session.state().catalog.assets.contains_key(&created));
    });
}

#[test]
fn duplicate_requires_source_read_even_with_project_write_grants() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        f.policies(&[
            ("project.resource.duplicate", None, Effect::Allow),
            ("project.resource.create", None, Effect::Allow),
            ("asset.view", None, Effect::Allow),
            ("asset.view", Some(f.assets[0]), Effect::Deny),
        ])
        .await;
        f.rejected(ProjectCommand::DuplicateAssets {
            assets: vec![f.assets[0]],
            destination: ProjectEntryRef::Folder {
                path: AssetPath::new("Scenes").unwrap(),
            },
        })
        .await;
    });
}

struct BytesAdapter;
impl ProjectDomainAdapter for BytesAdapter {
    fn domain(&self) -> cell_semantics::SemanticName {
        "test.bytes".parse().unwrap()
    }
    fn supports(&self, kind: &AssetKind) -> bool {
        *kind == AssetKind::Binary
    }
    fn create_document(&self, _: db::AssetId) -> Result<Vec<u8>, ProjectCommandError> {
        Ok(vec![0])
    }
    fn apply_action(
        &self,
        _: db::AssetId,
        bytes: &[u8],
        _: u64,
        _: &cell_semantics::SemanticActionRequest,
    ) -> Result<ProjectDomainApplyResult, ProjectCommandError> {
        let mut bytes = bytes.to_vec();
        bytes.push(1);
        Ok(ProjectDomainApplyResult {
            bytes,
            diff: Default::default(),
            reverse_diff: Default::default(),
        })
    }
    fn validate_document(&self, _: &[u8]) -> Result<(), ProjectCommandError> {
        Ok(())
    }
}

#[test]
fn asset_only_domain_grants_work_and_checkpoint_checks_each_saved_asset() {
    pollster::block_on(async {
        let mut f = Fixture::new().await;
        let asset = f.assets[0];
        f.session
            .register_domain_adapter(std::sync::Arc::new(BytesAdapter))
            .unwrap();
        f.policies(&[
            ("project.domain.edit", Some(asset), Effect::Allow),
            ("project.domain.commit", Some(asset), Effect::Allow),
        ])
        .await;
        let action = cell_semantics::SemanticActionRequest {
            request_id: f.ids.generate(),
            target: cell_semantics::SemanticRef::persistent(
                "test.bytes".parse().unwrap(),
                asset.into_raw(),
            ),
            operation: "test.append".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: None,
            dry_run: false,
        };
        f.applied(ProjectCommand::ApplySemanticAction {
            asset,
            request: action,
        })
        .await;
        f.applied(ProjectCommand::CommitWorkingCopy {
            asset,
            message: "saved".into(),
        })
        .await;
        f.policies(&[
            ("project.checkpoint", None, Effect::Allow),
            ("asset.view", None, Effect::Allow),
            ("asset.view", Some(asset), Effect::Deny),
        ])
        .await;
        f.rejected(ProjectCommand::CreateCheckpoint {
            message: "denied snapshot".into(),
        })
        .await;
    });
}
