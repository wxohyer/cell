use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_storage::{MemoryStorage, Storage};
use db::{AssetId, AssetKind, AssetPath, AssetRecord, HistoryLimits, ResourceCatalog};

struct Fixture<S> {
    session: ProjectResourceSession<S, SequenceIdGenerator>,
    principal: PrincipalContext,
    ids: SequenceIdGenerator,
    blueprint: AssetId,
    image: AssetId,
}

impl<S: AsyncStorage> Fixture<S> {
    async fn new(storage: S, legacy: bool) -> Self {
        let mut ids = SequenceIdGenerator::new(73_000_000);
        let project = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let mut catalog = ResourceCatalog::new(project, "Settings");
        crate::host::bootstrap_local_permissions(&mut catalog, &principal, "test").unwrap();
        let blueprint = ids.generate();
        let image = ids.generate();
        for (asset, kind, name) in [
            (blueprint, AssetKind::Blueprint, "main.blueprint"),
            (image, AssetKind::Image, "icon.png"),
        ] {
            let now = chrono::Utc::now();
            catalog.assets.insert(
                asset,
                AssetRecord {
                    id: asset,
                    kind,
                    path: AssetPath::new(format!("Assets/{name}")).unwrap(),
                    display_name: name.into(),
                    tags: Default::default(),
                    current_revision: None,
                    created_at: now,
                    updated_at: now,
                },
            );
        }
        let mut state = ProjectResourceState::new(catalog, BTreeMap::new()).unwrap();
        state.working_copies.insert(
            blueprint,
            crate::ProjectWorkingCopy {
                domain: "test.unsaved".into(),
                revision: 7,
                bytes: b"keep my unsaved author text".to_vec().into(),
                dirty: true,
            },
        );
        let mut manifest = ProjectManifest::new(project, "Settings");
        manifest.extensions.insert(
            "vendor_extension".into(),
            serde_json::json!({"enabled": true, "value": "keep"}),
        );
        let path = VirtualPath::new(StorageScheme::Project, MANIFEST_PATH).unwrap();
        if !legacy {
            storage
                .write_atomic_async(
                    &path,
                    &serde_json::to_vec_pretty(&manifest).unwrap(),
                    &OperationContext::default(),
                )
                .await
                .unwrap();
        }
        let mut session = ProjectResourceSession::create(
            storage,
            state,
            ProjectAccessMode::Writable,
            SequenceIdGenerator::new(74_000_000),
            HistoryLimits::default(),
        )
        .await
        .unwrap();
        if legacy {
            session
                .storage()
                .write_atomic_async(
                    &path,
                    &serde_json::to_vec_pretty(&manifest).unwrap(),
                    &OperationContext::default(),
                )
                .await
                .unwrap();
        }
        session
            .register_entrypoint_policy(crate::ProjectEntrypointPolicy {
                role: "main".into(),
                allowed_kinds: vec![AssetKind::Blueprint],
            })
            .unwrap();
        Self {
            session,
            principal,
            ids,
            blueprint,
            image,
        }
    }

    async fn view(&self) -> ProjectSettingsView {
        self.session
            .query_project_settings(
                &self.principal,
                &ProjectSettingsQuery {
                    project: self.session.state().catalog.project_id,
                    expected_revision: self.session.revision(),
                },
            )
            .await
            .unwrap()
    }
    fn request(&mut self, command: ProjectCommand) -> ProjectCommandRequest {
        ProjectCommandRequest {
            command_id: self.ids.generate(),
            expected_revision: self.session.revision(),
            principal: self.principal.clone(),
            label: "项目设置".into(),
            merge_key: None,
            dry_run: false,
            command,
        }
    }
    async fn execute(&mut self, command: ProjectCommand) -> ProjectCommandResult {
        let request = self.request(command);
        self.session.execute(&request).await
    }
    async fn manifest(&self) -> ProjectManifest {
        read_manifest(
            self.session.storage(),
            self.session.state().catalog.project_id,
        )
        .await
        .unwrap()
        .0
    }
    async fn write_manifest(&self, manifest: &ProjectManifest) {
        self.session
            .storage()
            .write_atomic_async(
                &VirtualPath::new(StorageScheme::Project, MANIFEST_PATH).unwrap(),
                &serde_json::to_vec_pretty(manifest).unwrap(),
                &OperationContext::default(),
            )
            .await
            .unwrap();
    }
}

#[test]
fn settings_and_main_are_one_reversible_publication_and_invalid_main_changes_nothing() {
    pollster::block_on(async {
        let mut f = Fixture::new(MemoryStorage::default(), false).await;
        let initial = f.view().await;
        assert!(!initial.requires_upgrade);
        let mut settings = initial.settings.clone();
        settings.name = "Engine".into();
        settings.author = "Cell".into();
        settings.description = "Four strokes\nPBR".into();
        settings.version = "1.2.0".into();
        settings.icon = "simulation".into();
        settings.main = Some(f.blueprint);
        let mut invalid = settings.clone();
        invalid.main = Some(f.image);
        let before_state = f.session.state().clone();
        let rejected = f
            .execute(ProjectCommand::UpdateProjectSettings {
                settings: invalid,
                expected_manifest: initial.manifest_hash,
            })
            .await;
        assert_ne!(rejected.status, ProjectCommandStatus::Applied);
        assert_eq!(f.session.state(), &before_state);
        assert_eq!(f.view().await.manifest_hash, initial.manifest_hash);
        let result = f
            .execute(ProjectCommand::UpdateProjectSettings {
                settings: settings.clone(),
                expected_manifest: initial.manifest_hash,
            })
            .await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(result.revision.value(), initial.revision.value() + 1);
        assert_eq!(f.session.history_state().undo_len, 1);
        assert_eq!(f.manifest().await.settings(), settings);
        assert_eq!(
            f.manifest().await.extensions["vendor_extension"],
            serde_json::json!({"enabled": true, "value": "keep"})
        );
        assert_eq!(
            f.session.state().working_copies,
            before_state.working_copies
        );
        assert_eq!(
            f.execute(ProjectCommand::Undo).await.status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(f.manifest().await.settings(), initial.settings);
        assert_eq!(
            f.execute(ProjectCommand::Redo).await.status,
            ProjectCommandStatus::Applied
        );
        assert_eq!(f.manifest().await.settings(), settings);
        let result = f
            .execute(ProjectCommand::SetEntrypoint {
                role: "main".into(),
                asset: None,
            })
            .await;
        assert_eq!(result.status, ProjectCommandStatus::Applied);
        assert!(f.manifest().await.settings().main.is_none());
    });
}

#[test]
fn external_manifest_is_hash_bound_and_refresh_preserves_unsaved_documents() {
    pollster::block_on(async {
        let mut f = Fixture::new(MemoryStorage::default(), false).await;
        assert_eq!(
            f.execute(ProjectCommand::SetEntrypoint {
                role: "main".into(),
                asset: Some(f.blueprint)
            })
            .await
            .status,
            ProjectCommandStatus::Applied
        );
        let view = f.view().await;
        let original_state = f.session.state().clone();
        let mut settings = view.settings;
        settings.name = "Local".into();
        let request = f.request(ProjectCommand::UpdateProjectSettings {
            settings,
            expected_manifest: view.manifest_hash,
        });
        let prepared = f.session.prepare_command(&request).await.unwrap();
        let mut manifest = f.manifest().await;
        manifest.author = "External author".into();
        f.write_manifest(&manifest).await;
        assert_eq!(
            f.session.apply_prepared(prepared).await.status,
            ProjectCommandStatus::Conflict
        );
        assert_eq!(f.session.state(), &original_state);
        let external = f.view().await;
        assert_eq!(external.settings.main, Some(f.blueprint));
        assert_eq!(
            external.external_settings.as_ref().unwrap().main,
            Some(f.blueprint)
        );
        assert_eq!(
            external.external_settings.as_ref().unwrap().author,
            "External author"
        );
        let result = f
            .execute(ProjectCommand::UpdateProjectSettings {
                settings: external.settings,
                expected_manifest: external.manifest_hash,
            })
            .await;
        assert_eq!(result.status, ProjectCommandStatus::Conflict);
        let result = f
            .execute(ProjectCommand::RefreshProjectSettings {
                expected_manifest: external.manifest_hash,
            })
            .await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(f.view().await.settings.author, "External author");
        assert_eq!(
            f.session.state().working_copies,
            original_state.working_copies
        );
        assert!(f.view().await.external_settings.is_none());
    });
}

#[test]
fn settings_require_asset_view_for_accepted_external_and_unchanged_main() {
    use cell_permission::{Effect, PolicyRule, SubjectSelector};
    pollster::block_on(async {
        let mut f = Fixture::new(MemoryStorage::default(), false).await;
        assert_eq!(
            f.execute(ProjectCommand::SetEntrypoint {
                role: "main".into(),
                asset: Some(f.blueprint)
            })
            .await
            .status,
            ProjectCommandStatus::Applied
        );
        let original = f.view().await;
        let mut settings = original.settings.clone();
        settings.author = "Changed information only".into();
        let request = f.request(ProjectCommand::UpdateProjectSettings {
            settings: settings.clone(),
            expected_manifest: original.manifest_hash,
        });
        let prepared = f.session.prepare_command(&request).await.unwrap();
        let asset_scope = db::asset_scope(&f.session.state().catalog, f.blueprint).unwrap();
        assert!(
            prepared
                .change
                .authorization_requirements(false)
                .iter()
                .any(
                    |requirement| requirement.capability.as_str() == "asset.view"
                        && requirement.scope == asset_scope
                ),
            "unchanged main retains its prepare/apply read obligation"
        );
        assert_eq!(
            f.session.apply_prepared(prepared).await.status,
            ProjectCommandStatus::Applied
        );
        let saved = f.view().await;
        let mut policies = f.session.state().catalog.policies.clone();
        policies
            .insert(PolicyRule::new(
                f.ids.generate(),
                SubjectSelector::Principal(f.principal.principal()),
                "asset.view".parse().unwrap(),
                asset_scope,
                Effect::Deny,
            ))
            .unwrap();
        f.session
            .replace_policies_from_trusted_host(policies)
            .await
            .unwrap();
        let query = ProjectSettingsQuery {
            project: f.session.state().catalog.project_id,
            expected_revision: f.session.revision(),
        };
        let denied = f
            .session
            .query_project_settings(&f.principal, &query)
            .await
            .unwrap_err();
        assert_eq!(denied.code, ProjectErrorCode::PermissionDenied);
        assert!(!denied.message.contains(&f.blueprint.to_string()));
        settings.description = "Another edit retaining main".into();
        let request = f.request(ProjectCommand::UpdateProjectSettings {
            settings,
            expected_manifest: saved.manifest_hash,
        });
        let denied = f
            .session
            .prepare_command(&request)
            .await
            .err()
            .expect("unchanged main is still an authorized read");
        assert_eq!(denied.code, ProjectErrorCode::PermissionDenied);
        assert!(!denied.message.contains(&f.blueprint.to_string()));
        let result = f.execute(ProjectCommand::Undo).await;
        assert_eq!(
            result.diagnostics[0].code,
            ProjectErrorCode::PermissionDenied,
            "settings history also requires the unchanged main reference"
        );
        assert!(
            !result.diagnostics[0]
                .message
                .contains(&f.blueprint.to_string())
        );

        let mut external = Fixture::new(MemoryStorage::default(), false).await;
        let mut policies = external.session.state().catalog.policies.clone();
        policies
            .insert(PolicyRule::new(
                external.ids.generate(),
                SubjectSelector::Principal(external.principal.principal()),
                "asset.view".parse().unwrap(),
                db::asset_scope(&external.session.state().catalog, external.blueprint).unwrap(),
                Effect::Deny,
            ))
            .unwrap();
        external
            .session
            .replace_policies_from_trusted_host(policies)
            .await
            .unwrap();
        let mut manifest = external.manifest().await;
        manifest
            .entrypoints
            .insert("main".into(), external.blueprint);
        external.write_manifest(&manifest).await;
        let query = ProjectSettingsQuery {
            project: external.session.state().catalog.project_id,
            expected_revision: external.session.revision(),
        };
        let denied = external
            .session
            .query_project_settings(&external.principal, &query)
            .await
            .unwrap_err();
        assert_eq!(denied.code, ProjectErrorCode::PermissionDenied);
        assert!(!denied.message.contains(&external.blueprint.to_string()));
        let hash = read_manifest(external.session.storage(), query.project)
            .await
            .unwrap()
            .1;
        let result = external
            .execute(ProjectCommand::RefreshProjectSettings {
                expected_manifest: hash,
            })
            .await;
        assert_eq!(
            result.diagnostics[0].code,
            ProjectErrorCode::PermissionDenied
        );
        assert!(
            !result.diagnostics[0]
                .message
                .contains(&external.blueprint.to_string())
        );
    });
}

#[test]
fn old_projects_require_an_explicit_barrier_and_keep_the_session_entrypoint() {
    pollster::block_on(async {
        let mut f = Fixture::new(MemoryStorage::default(), true).await;
        assert_eq!(
            f.execute(ProjectCommand::SetEntrypoint {
                role: "main".into(),
                asset: Some(f.blueprint)
            })
            .await
            .status,
            ProjectCommandStatus::Applied
        );
        let view = f.view().await;
        assert!(view.requires_upgrade);
        let legacy_hash = view.manifest_hash;
        let mut new_settings = view.settings.clone();
        new_settings.author = "new".into();
        assert_eq!(
            f.execute(ProjectCommand::UpdateProjectSettings {
                settings: new_settings,
                expected_manifest: view.manifest_hash
            })
            .await
            .status,
            ProjectCommandStatus::Conflict
        );
        let before = f.session.revision();
        let result = f.execute(ProjectCommand::UpgradeProjectSettings).await;
        assert_eq!(
            result.status,
            ProjectCommandStatus::Applied,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(
            result.revision.value(),
            before.value() + 2,
            "existing migration barrier and final publication"
        );
        let view = f.view().await;
        assert!(!view.requires_upgrade);
        assert!(view.external_settings.is_none());
        assert_eq!(view.settings.main, Some(f.blueprint));
        assert_eq!(f.manifest().await.settings().main, Some(f.blueprint));
        assert!(
            f.session
                .storage()
                .metadata(
                    &VirtualPath::new(
                        StorageScheme::Project,
                        format!(".cell/domain-migrations/objects/{}", legacy_hash.hex())
                    )
                    .unwrap()
                )
                .is_ok(),
            "explicit upgrade preserves the original manifest backup"
        );
    });
}

#[test]
fn settings_permission_and_complete_project_identity_are_checked() {
    pollster::block_on(async {
        let mut f = Fixture::new(MemoryStorage::default(), false).await;
        let view = f.view().await;
        let mut request = f.request(ProjectCommand::UpdateProjectSettings {
            settings: view.settings,
            expected_manifest: view.manifest_hash,
        });
        request.principal = PrincipalContext::new(f.ids.generate());
        let result = f.session.execute(&request).await;
        assert_eq!(
            result.diagnostics[0].code,
            ProjectErrorCode::PermissionDenied
        );
        let query = ProjectSettingsQuery {
            project: f.ids.generate(),
            expected_revision: f.session.revision(),
        };
        assert_eq!(
            f.session
                .query_project_settings(&f.principal, &query)
                .await
                .unwrap_err()
                .code,
            ProjectErrorCode::InvalidTarget
        );
    });
}

#[test]
fn every_settings_publication_failure_recovers_consistent_manifest_and_authority() {
    use crate::test_support::CrashStorage;
    use std::sync::atomic::Ordering;
    pollster::block_on(async {
        let mut baseline = Fixture::new(CrashStorage::default(), false).await;
        let view = baseline.view().await;
        let mut new_settings = view.settings.clone();
        new_settings.name = "After".into();
        new_settings.main = Some(baseline.blueprint);
        let initial_writes = baseline.session.storage().writes.load(Ordering::SeqCst);
        assert_eq!(
            baseline
                .execute(ProjectCommand::UpdateProjectSettings {
                    settings: new_settings.clone(),
                    expected_manifest: view.manifest_hash
                })
                .await
                .status,
            ProjectCommandStatus::Applied
        );
        let boundaries = baseline.session.storage().writes.load(Ordering::SeqCst) - initial_writes;
        assert!(boundaries > 0);
        for failure in 1..=boundaries {
            let mut f = Fixture::new(CrashStorage::default(), false).await;
            let view = f.view().await;
            let fail_at = f.session.storage().writes.load(Ordering::SeqCst) + failure;
            f.session.storage().fail_at.store(fail_at, Ordering::SeqCst);
            let result = f
                .execute(ProjectCommand::UpdateProjectSettings {
                    settings: new_settings.clone(),
                    expected_manifest: view.manifest_hash,
                })
                .await;
            let storage = f.session.into_storage();
            storage.fail_at.store(0, Ordering::SeqCst);
            let reopened = ProjectResourceSession::open(
                storage,
                ProjectAccessMode::Writable,
                SequenceIdGenerator::new(75_000_000),
                HistoryLimits::default(),
            )
            .await
            .unwrap();
            let disk = read_manifest(reopened.storage(), reopened.state().catalog.project_id)
                .await
                .unwrap()
                .0
                .settings();
            let accepted = current_settings(reopened.state());
            assert_eq!(disk, accepted, "boundary {failure}");
            assert!(
                accepted == view.settings || accepted == new_settings,
                "boundary {failure}"
            );
            if result.status == ProjectCommandStatus::Applied {
                assert_eq!(accepted, new_settings);
            }
        }
    });
}
