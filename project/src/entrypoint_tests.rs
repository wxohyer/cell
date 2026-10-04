use super::*;
use crate::ProjectEntryRef;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_storage::{MemoryStorage, OperationContext, Storage, VirtualPath};
use db::{AssetPath, AssetRecord, HistoryLimits, ResourceCatalog};

type Session = ProjectResourceSession<MemoryStorage, SequenceIdGenerator>;
struct Fixture {
    session: Session,
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    assets: Vec<AssetId>,
}
impl Fixture {
    async fn new(unsupported_main: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(12_500_000);
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(ids.generate(), "entrypoint policy");
        for capability in [
            "project.view",
            "asset.view",
            "project.resource.set_entrypoint",
            "project.resource.create",
            "project.resource.delete",
            "project.resource.restore",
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
        let mut assets = vec![];
        for (index, kind) in [
            AssetKind::Blueprint,
            AssetKind::Custom("ui".into()),
            AssetKind::Scene,
            AssetKind::Image,
            AssetKind::Prefab,
        ]
        .into_iter()
        .enumerate()
        {
            let id = ids.generate();
            assets.push(id);
            catalog.assets.insert(
                id,
                AssetRecord {
                    id,
                    kind,
                    path: AssetPath::new(format!("Assets/item-{index}")).unwrap(),
                    display_name: format!("item-{index}"),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: chrono::Utc::now(),
                    updated_at: chrono::Utc::now(),
                },
            );
        }
        // This is current-format data; the Host may later tighten its role policy.
        let entries = if unsupported_main {
            std::collections::BTreeMap::from([("main".into(), assets[3])])
        } else {
            Default::default()
        };
        let state = ProjectResourceState::new(catalog, entries).unwrap();
        let session = Session::create(
            MemoryStorage::default(),
            state,
            ProjectAccessMode::Writable,
            ids.clone(),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        Self {
            session,
            principal,
            ids,
            assets,
        }
    }
    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision,
            principal: self.principal.clone(),
            label: "入口回归".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    async fn execute(&mut self, command: ProjectCommand) -> ProjectCommandResult {
        let request = self.request(command);
        self.session.execute(&request).await
    }
    fn query(&self) -> ProjectEntrypointQuery {
        ProjectEntrypointQuery {
            project: self.session.state.catalog.project_id,
            expected_revision: self.session.revision,
            role: "main".into(),
        }
    }
    fn policy(&mut self, kinds: Vec<AssetKind>) {
        self.session
            .register_entrypoint_policy(ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: kinds,
            })
            .unwrap();
    }
    fn head(&self) -> Vec<u8> {
        self.session
            .storage
            .read(
                &VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap(),
                &OperationContext::default(),
            )
            .unwrap()
    }
}
fn main(asset: Option<AssetId>) -> ProjectCommand {
    ProjectCommand::SetEntrypoint {
        role: "main".into(),
        asset,
    }
}
fn kinds() -> Vec<AssetKind> {
    vec![
        AssetKind::Blueprint,
        AssetKind::Scene,
        AssetKind::Custom("ui".into()),
    ]
}

#[test]
fn main_policy_accepts_three_declared_kinds_and_rejects_undeclared_or_missing_targets() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        let before = f.session.state.clone();
        let head = f.head();
        let result = f.execute(main(Some(f.assets[0]))).await;
        assert_eq!(result.status, ProjectCommandStatus::Unsupported);
        assert_eq!(f.session.state, before);
        assert_eq!(f.head(), head);
        f.policy(kinds());
        for index in 0..3 {
            assert_eq!(
                f.execute(main(Some(f.assets[index]))).await.status,
                ProjectCommandStatus::Applied
            );
        }
        let before = f.session.state.clone();
        let h = f.session.history_state();
        let head = f.head();
        for index in 3..5 {
            assert_eq!(
                f.execute(main(Some(f.assets[index]))).await.status,
                ProjectCommandStatus::Unsupported
            );
        }
        let missing = f.ids.generate();
        assert_eq!(
            f.execute(main(Some(missing))).await.status,
            ProjectCommandStatus::Rejected
        );
        assert_eq!(f.session.state, before);
        assert_eq!(f.session.history_state(), h);
        assert_eq!(f.head(), head);
        assert_eq!(
            f.execute(main(None)).await.status,
            ProjectCommandStatus::Applied
        );
        assert!(!f.session.state.entrypoints.contains_key("main"));
    });
}

#[test]
fn policy_registration_is_idempotent_and_changes_invalidate_prepared_without_author_changes() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        f.policy(kinds());
        let req = f.request(main(Some(f.assets[0])));
        let plan = f.session.prepare_command(&req).await.unwrap();
        let before = f.session.state.clone();
        let head = f.head();
        let history = f.session.history_state();
        let epoch = f.session.state_epoch;
        let generation = f.session.entrypoint_policy_generation;
        f.policy(vec![
            AssetKind::Custom("ui".into()),
            AssetKind::Blueprint,
            AssetKind::Scene,
            AssetKind::Scene,
        ]);
        assert_eq!(f.session.state_epoch, epoch);
        assert_eq!(f.session.entrypoint_policy_generation, generation);
        assert_eq!(
            f.session.apply_prepared(plan).await.status,
            ProjectCommandStatus::Applied
        );
        let req = f.request(main(Some(f.assets[2])));
        let plan = f.session.prepare_command(&req).await.unwrap();
        let revision = f.session.revision;
        let before_change = f.session.state.clone();
        let after_head = f.head();
        f.policy(vec![AssetKind::Scene]);
        assert_eq!(f.session.revision, revision);
        assert_eq!(f.session.state, before_change);
        assert_eq!(f.head(), after_head);
        assert_eq!(
            f.session.apply_prepared(plan).await.status,
            ProjectCommandStatus::Conflict
        );
        assert_eq!(f.session.state, before_change);
        assert_eq!(before.entrypoints.len(), 0);
        assert!(!head.is_empty());
        assert_eq!(history.undo_len, 0);
        let epoch = f.session.state_epoch;
        assert!(
            f.session
                .register_entrypoint_policy(ProjectEntrypointPolicy {
                    role: "bad role".into(),
                    allowed_kinds: kinds()
                })
                .is_err()
        );
        assert_eq!(f.session.state_epoch, epoch);
    });
}

#[test]
fn policy_gates_dry_run_history_and_restore_but_requires_explicit_current_main_repair() {
    pollster::block_on(async {
        let mut f = Fixture::new(true).await;
        f.policy(kinds());
        let folder = ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: f.session.state.catalog.project_id,
            },
            name: "ordinary".into(),
        };
        assert_eq!(
            f.execute(folder.clone()).await.status,
            ProjectCommandStatus::Unsupported
        );
        let mut dry = f.request(main(Some(f.assets[4])));
        dry.dry_run = true;
        let before = f.session.state.clone();
        let head = f.head();
        assert_eq!(
            f.session.execute(&dry).await.status,
            ProjectCommandStatus::Unsupported
        );
        assert_eq!(f.session.state, before);
        assert_eq!(f.head(), head);
        assert_eq!(
            f.execute(main(Some(f.assets[0]))).await.status,
            ProjectCommandStatus::Applied
        );
        let before = f.session.state.clone();
        let history = f.session.history_state();
        let head = f.head();
        assert_eq!(
            f.execute(ProjectCommand::Undo).await.status,
            ProjectCommandStatus::Unsupported
        );
        assert_eq!(f.session.state, before);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.head(), head);
        f.policy(vec![AssetKind::Image, AssetKind::Blueprint]);
        assert_eq!(
            f.execute(ProjectCommand::Undo).await.status,
            ProjectCommandStatus::Applied
        );
        f.policy(vec![AssetKind::Image]);
        let history = f.session.history_state();
        assert_eq!(
            f.execute(ProjectCommand::Redo).await.status,
            ProjectCommandStatus::Unsupported
        );
        assert_eq!(f.session.history_state(), history);
        assert_eq!(
            f.execute(main(None)).await.status,
            ProjectCommandStatus::Applied
        );
        f.policy(kinds());
        assert_eq!(
            f.execute(main(Some(f.assets[0]))).await.status,
            ProjectCommandStatus::Applied
        );
        let target = ProjectEntryRef::Asset { id: f.assets[0] };
        assert_eq!(
            f.execute(ProjectCommand::DeleteEntries {
                targets: vec![target.clone()]
            })
            .await
            .status,
            ProjectCommandStatus::Applied
        );
        f.policy(vec![AssetKind::Scene]);
        let before = f.session.state.clone();
        let history = f.session.history_state();
        assert_eq!(
            f.execute(ProjectCommand::RestoreEntries {
                targets: vec![target]
            })
            .await
            .status,
            ProjectCommandStatus::Unsupported
        );
        assert_eq!(f.session.state, before);
        assert_eq!(f.session.history_state(), history);
    });
}

#[test]
fn current_query_tracks_set_undo_redo_and_rejects_permissions_stale_versions_and_heads() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        f.policy(kinds());
        let q = f.query();
        let before = f.session.state.clone();
        let head = f.head();
        let history = f.session.history_state();
        let empty = f.session.query_entrypoint(&f.principal, &q).await.unwrap();
        assert!(empty.entry.is_none());
        assert_eq!(empty.policy_generation, 1);
        assert!(empty.policy.is_some());
        assert_eq!(f.session.state, before);
        assert_eq!(f.head(), head);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(
            f.execute(main(Some(f.assets[1]))).await.status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(
            f.session
                .query_entrypoint(&f.principal, &q)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
        let view = f
            .session
            .query_entrypoint(&f.principal, &f.query())
            .await
            .unwrap();
        assert_eq!(view.entry.unwrap().asset, f.assets[1]);
        assert_eq!(
            f.execute(ProjectCommand::Undo).await.status,
            ProjectCommandStatus::Applied
        );
        assert!(
            f.session
                .query_entrypoint(&f.principal, &f.query())
                .await
                .unwrap()
                .entry
                .is_none()
        );
        assert_eq!(
            f.execute(ProjectCommand::Redo).await.status,
            ProjectCommandStatus::Applied
        );
        f.session.access_mode = ProjectAccessMode::ReadOnly;
        assert_eq!(
            f.session
                .query_entrypoint(&f.principal, &f.query())
                .await
                .unwrap()
                .entry
                .unwrap()
                .asset,
            f.assets[1]
        );
        let outsider = PrincipalContext::new(f.ids.generate());
        assert_eq!(
            f.session
                .query_entrypoint(&outsider, &f.query())
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::PermissionDenied
        );
        let mut policy = f.session.state.catalog.policies.clone();
        policy
            .insert(PolicyRule::new(
                f.ids.generate(),
                SubjectSelector::Principal(f.principal.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&f.session.state.catalog, f.assets[1]).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        f.session.access_mode = ProjectAccessMode::Writable;
        f.session
            .replace_policies_from_trusted_host(policy)
            .await
            .unwrap();
        let denied = f
            .session
            .query_entrypoint(&f.principal, &f.query())
            .await
            .unwrap_err();
        assert_eq!(denied.code, ProjectErrorCode::PermissionDenied);
        assert!(!denied.message.contains(&f.assets[1].to_string()));
        assert!(!denied.message.contains("item-1"));
        assert!(!denied.message.contains("Assets/"));
        f.session
            .storage
            .write_atomic(
                &VirtualPath::new(StorageScheme::Project, ".cell/HEAD.json").unwrap(),
                b"{}",
                &OperationContext::default(),
            )
            .unwrap();
        assert_eq!(
            f.session
                .query_entrypoint(&f.principal, &f.query())
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::RevisionConflict
        );
    });
}

#[test]
fn all_declared_targets_are_validated_even_when_unchanged() {
    pollster::block_on(async {
        let mut f = Fixture::new(true).await;
        f.policy(kinds());
        let before = f.session.state.clone();
        assert_eq!(
            f.session
                .validate_entrypoint_transition(&before, &before)
                .unwrap_err()
                .code,
            ProjectErrorCode::Unsupported
        );
        let mut candidate = before.clone();
        candidate.catalog.assets.get_mut(&f.assets[3]).unwrap().kind = AssetKind::Prefab;
        assert_eq!(
            f.session
                .validate_entrypoint_transition(&before, &candidate)
                .unwrap_err()
                .code,
            ProjectErrorCode::Unsupported
        );
        candidate.catalog.assets.get_mut(&f.assets[3]).unwrap().kind = AssetKind::Scene;
        f.session
            .validate_entrypoint_transition(&before, &candidate)
            .unwrap();
    });
}

#[cfg(feature = "memory-first-authoring")]
#[test]
fn memory_history_cannot_restore_a_disallowed_main_entrypoint() {
    pollster::block_on(async {
        let mut f = Fixture::new(true).await;
        f.policy(kinds());
        assert_eq!(
            f.execute(main(Some(f.assets[0]))).await.status,
            ProjectCommandStatus::Applied
        );
        let before = f.session.state.clone();
        let history = f.session.history_state();
        let cursor = f.session.edit_cursor();
        let request = crate::ProjectSessionEditRequest {
            command: f.request(ProjectCommand::Undo),
            expected: cursor,
        };
        let result = f.session.accept_in_session(&request).await;
        assert_eq!(result.status, crate::ProjectSessionEditStatus::Unsupported);
        assert_eq!(f.session.state, before);
        assert_eq!(f.session.history_state(), history);
        assert_eq!(f.session.edit_cursor(), cursor);
    });
}

#[test]
fn declarations_are_bounded_and_failed_registration_preserves_policy_and_prepared_state() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        f.policy(kinds());
        let epoch = f.session.state_epoch;
        let generation = f.session.entrypoint_policy_generation;
        for policy in [
            ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: vec![AssetKind::Scene; 65],
            },
            ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: vec![AssetKind::Custom("x".repeat(129))],
            },
        ] {
            assert!(f.session.register_entrypoint_policy(policy).is_err());
            assert_eq!(f.session.state_epoch, epoch);
            assert_eq!(f.session.entrypoint_policy_generation, generation);
        }
        for index in 1..MAX_POLICIES {
            f.session
                .register_entrypoint_policy(ProjectEntrypointPolicy {
                    role: format!("entry-{index}"),
                    allowed_kinds: vec![AssetKind::Scene],
                })
                .unwrap();
        }
        let policies = f.session.entrypoint_policies.clone();
        let epoch = f.session.state_epoch;
        assert_eq!(
            f.session
                .register_entrypoint_policy(ProjectEntrypointPolicy {
                    role: "overflow".into(),
                    allowed_kinds: vec![AssetKind::Scene],
                })
                .unwrap_err()
                .code,
            ProjectErrorCode::BudgetExceeded
        );
        assert_eq!(f.session.state_epoch, epoch);
        assert_eq!(f.session.entrypoint_policies, policies);
        assert_eq!(f.session.history_state().undo_len, 0);
    });
}

#[test]
fn preparation_checks_affected_permissions_before_reporting_entrypoint_policy_failures() {
    pollster::block_on(async {
        let mut f = Fixture::new(false).await;
        f.policy(kinds());
        let mut req = f.request(main(Some(f.assets[3])));
        req.principal = PrincipalContext::new(f.ids.generate());
        let err = match f.session.prepare_command(&req).await {
            Err(error) => error,
            Ok(_) => panic!("unauthorized preparation succeeded"),
        };
        assert_eq!(err.code, ProjectErrorCode::PermissionDenied);
        assert_eq!(f.session.state.entrypoints.len(), 0);
    });
}
