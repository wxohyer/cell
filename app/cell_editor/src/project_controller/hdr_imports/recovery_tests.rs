//! HDR 导入异常恢复与所有权一致性单元测试。

use super::*;
#[cfg(feature = "memory-authoring-test")]
#[test]
fn hdr_unknown_session_acceptance_cannot_use_durable_absence_to_retire_its_owner() {
    pollster::block_on(async {
        let (_dir, mut controller) =
            super::super::tests::controller_fixture("HdrUnknownAuthor");
        let project = controller.current_project_id().unwrap();
        let request = controller
            .plan_hdr_texture_import(
                project,
                ProjectEntryRef::Project { id: project },
                cell_project::ProjectImportFile {
                    name: "Unknown.hdr".into(),
                    bytes: bytes(),
                },
            )
            .unwrap();
        let session = controller.session.clone().unwrap();
        let cursor = session.edit_cursor().unwrap();
        let job = ProjectHdrTextureImport::begin(
            session.as_ref(),
            request.options,
            request.target,
            request.revision,
            OperationContext::default(),
        )
        .await
        .unwrap();
        let plan = job.prepare(session.as_ref(), &request.bytes).await.unwrap();
        let accepted = session
            .accept_prepared_session_edit(plan, cursor)
            .await
            .unwrap();
        assert_eq!(
            accepted.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession
        );
        let owner = Arc::new(RetainedHdrImport {
            project,
            session,
            generation: controller.session_binding_generation,
            job,
            command: Some(accepted.command_id),
            unknown_write: true,
            author_cursor: Some(cursor),
            author_query: None,
            message: "injected lost acceptance notification".into(),
            witness: None,
        });
        controller.hdr_imports.retained = Some(owner.clone());
        let history = owner.session.history_state().unwrap();
        let outcome = controller.verify_hdr_import_result();
        let replies = super::super::tests::drain_scene_tasks(&mut controller, outcome);
        assert!(replies.iter().any(|r| r.error_code.is_some()));
        assert!(controller.has_hdr_import_recovery());
        assert_eq!(owner.session.history_state().unwrap(), history);
        assert_eq!(owner.session.edit_cursor().unwrap(), accepted.to);
        assert_eq!(owner.session.current_catalog().unwrap().assets.len(), 2);
    });
}
struct RecoveryCallback {
    completed: std::sync::atomic::AtomicBool,
    calls: std::sync::atomic::AtomicUsize,
    deny: std::sync::atomic::AtomicBool,
    expected: cell_project::ProjectRevision,
}
struct RecoveryReadPort {
    inner: ProjectSessionHandle,
    fault: bool,
    deny: bool,
    callback: Option<Arc<RecoveryCallback>>,
}
impl cell_project::ProjectSessionQueryPort for RecoveryReadPort {
    fn access_mode(&self) -> Result<ProjectAccessMode, ProjectSessionPortError> {
        self.inner.access_mode()
    }
    #[cfg(feature = "memory-authoring-test")]
    fn edit_cursor(&self) -> Result<cell_project::ProjectEditCursor, ProjectSessionPortError> {
        self.inner.edit_cursor()
    }
    #[cfg(feature = "memory-authoring-test")]
    fn author_cursor(
        &self,
    ) -> Result<Option<cell_project::ProjectEditCursor>, ProjectSessionPortError> {
        self.inner.author_cursor()
    }
    #[cfg(feature = "memory-authoring-test")]
    fn session_is_fully_published(
        &self,
        project: ProjectId,
        cursor: cell_project::ProjectEditCursor,
    ) -> Result<bool, ProjectSessionPortError> {
        self.inner.session_is_fully_published(project, cursor)
    }
    fn has_unsaved_author_changes(&self) -> Result<bool, ProjectSessionPortError> {
        self.inner.has_unsaved_author_changes()
    }
    fn read_resource_blob(
        &self,
        request: cell_project::ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'_, cell_project::ProjectResourceBlob> {
        self.inner.read_resource_blob(request, context)
    }
    fn manifest(&self) -> &db::ProjectManifest {
        self.inner.manifest()
    }
    fn current_explorer_snapshot(
        &self,
    ) -> Result<cell_project::ProjectExplorerSnapshot, ProjectSessionPortError> {
        if self.fault
            && self
                .callback
                .as_ref()
                .is_none_or(|callback| !callback.completed.load(Ordering::Acquire))
        {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::RecoveryRequired,
                "injected old fault",
                "explicit reopen required",
            ))
        } else {
            self.inner.current_explorer_snapshot()
        }
    }
    fn current_catalog(&self) -> Result<db::ResourceCatalog, ProjectSessionPortError> {
        self.inner.current_catalog()
    }
    fn history_state(
        &self,
    ) -> Result<cell_project::ProjectHistoryState, ProjectSessionPortError> {
        self.inner.history_state()
    }
    fn authorize_asset_views(
        &self,
        p: ProjectId,
        a: &[db::AssetId],
        r: cell_project::ProjectRevision,
    ) -> Result<(), ProjectSessionPortError> {
        if self.deny
            || self
                .callback
                .as_ref()
                .is_some_and(|callback| callback.deny.load(Ordering::Acquire))
        {
            Err(ProjectSessionPortError::new(
                ProjectSessionErrorCode::PermissionDenied,
                "injected authorization",
                "denied",
            ))
        } else {
            self.inner.authorize_asset_views(p, a, r)
        }
    }
}
impl cell_project::ProjectSessionAdapterPort for RecoveryReadPort {
    fn register_domain_adapter(
        &self,
        a: Arc<dyn cell_project::ProjectDomainAdapter>,
    ) -> Result<(), ProjectSessionPortError> {
        self.inner.register_domain_adapter(a)
    }
    fn registered_domain_adapter_count(&self) -> Result<usize, ProjectSessionPortError> {
        self.inner.registered_domain_adapter_count()
    }
    fn registered_domain_names(&self) -> Result<Vec<String>, ProjectSessionPortError> {
        self.inner.registered_domain_names()
    }
}
impl cell_project::ProjectSessionCommandPort for RecoveryReadPort {
    fn retire_import_if_not_published<'a>(
        &'a self,
        run: &'a cell_project::ImportRun,
        context: OperationContext,
    ) -> cell_project::ProjectSessionFuture<'a, bool> {
        self.inner.retire_import_if_not_published(run, context)
    }
    fn execute_command<'a>(
        &'a self,
        c: ProjectCommand,
        l: String,
    ) -> cell_project::ProjectSessionFuture<'a, cell_project::ProjectCommandResult> {
        self.inner.execute_command(c, l)
    }
}
impl cell_project::ProjectSessionExternalPort for RecoveryReadPort {
    fn recover_failed_publication_and_reset_history(
        &self,
        revision: cell_project::ProjectRevision,
    ) -> cell_project::ProjectSessionFuture<'_, ()> {
        Box::pin(async move {
            if self.deny
                || self
                    .callback
                    .as_ref()
                    .is_some_and(|callback| callback.deny.load(Ordering::Acquire))
            {
                return Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::PermissionDenied,
                    "injected original writer recovery",
                    "denied",
                ));
            }
            let Some(callback) = self.callback.as_ref() else {
                return self
                    .inner
                    .recover_failed_publication_and_reset_history(revision)
                    .await;
            };
            assert_eq!(
                revision, callback.expected,
                "App must use frozen original writer baseline"
            );
            assert!(!self.inner.has_unsaved_author_changes()?);
            callback.calls.fetch_add(1, Ordering::AcqRel);
            callback.completed.store(true, Ordering::Release);
            Ok(())
        })
    }
    fn reload_external_changes(&self) -> cell_project::ProjectSessionFuture<'_, ()> {
        Box::pin(async { panic!("verification must not reload") })
    }
}
fn bytes() -> Vec<u8> {
    let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
    bytes.extend([128, 64, 32, 130, 128, 16, 0, 133]);
    bytes
}
async fn retained(controller: &mut ProjectController, publish: bool) -> Arc<RetainedHdrImport> {
    retained_source(controller, publish, bytes(), None).await
}
async fn retained_source(
    controller: &mut ProjectController,
    publish: bool,
    source_bytes: Vec<u8>,
    block_bytes: Option<usize>,
) -> Arc<RetainedHdrImport> {
    let project = controller.current_project_id().unwrap();
    let mut request = controller
        .plan_hdr_texture_import(
            project,
            ProjectEntryRef::Project { id: project },
            cell_project::ProjectImportFile {
                name: "Recover.hdr".into(),
                bytes: source_bytes.clone(),
            },
        )
        .unwrap();
    if let Some(block_bytes) = block_bytes {
        request.options.limits.block_bytes = block_bytes;
    }
    let max_output_blocks = request.options.limits.max_output_blocks;
    let source = request.options.source.clone();
    let session = controller.session.clone().unwrap();
    let job = ProjectHdrTextureImport::begin(
        session.as_ref(),
        request.options,
        request.target,
        request.revision,
        OperationContext::default(),
    )
    .await
    .unwrap();
    let plan = job.prepare(session.as_ref(), &request.bytes).await.unwrap();
    let command = plan.preview().command_id;
    let mut witness = HdrWitness::from_preview(
        plan.preview(),
        source,
        db::BlobId::for_bytes(&source_bytes),
        source_bytes.len() as u64,
        max_output_blocks,
    );
    if publish {
        let imported = session.apply_prepared(plan).await.unwrap();
        #[cfg(feature = "memory-authoring-test")]
        {
            assert_eq!(imported.status, ProjectCommandStatus::AcceptedInSession);
            let cursor = session.edit_cursor().unwrap();
            let saved = session
                .save_all_session_edits(
                    cell_id::SystemIdGenerator.generate(),
                    "Explicit Saved HDR recovery fixture".into(),
                    imported.revision,
                    cursor,
                )
                .await
                .unwrap();
            assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
            assert_eq!(saved.saved_through, cursor);
            assert!(session.session_is_fully_published(project, cursor).unwrap());
            // Saved chooses its real immutable versions. The import preview
            // alone cannot establish those versions or saved membership.
            let catalog = session.current_catalog().unwrap();
            if let Some(witness) = witness.as_mut() {
                witness.texture.revision =
                    catalog.assets[&witness.texture.asset].current_revision;
                witness.record.revision =
                    catalog.assets[&witness.record.asset].current_revision;
            }
        }
        #[cfg(not(feature = "memory-authoring-test"))]
        assert_eq!(imported.status, ProjectCommandStatus::Applied);
    }
    let owner = Arc::new(RetainedHdrImport {
        project,
        session,
        generation: controller.session_binding_generation,
        job,
        command: Some(command),
        message: "injected notification loss".into(),
        unknown_write: publish,
        witness,
        author_cursor: None,
        #[cfg(feature = "memory-authoring-test")]
        author_query: None,
    });
    controller.hdr_imports.retained = Some(owner.clone());
    owner
}
#[test]
fn hdr_recovery_published_exact_outputs_release_owner_without_resetting_history() {
    pollster::block_on(async {
        let (_dir, mut controller) = super::super::tests::controller_fixture("HdrRecoverExact");
        let owner = retained(&mut controller, true).await;
        let before = owner.session.history_state().unwrap();
        let outcome = controller.verify_hdr_import_result();
        let results = super::super::tests::drain_scene_tasks(&mut controller, outcome);
        assert!(
            results.iter().all(|r| r.error_code.is_none()),
            "{results:?}"
        );
        assert!(!controller.has_hdr_import_recovery());
        assert_eq!(owner.session.history_state().unwrap(), before);
        let project = controller.current_project_id().unwrap();
        let request = controller
            .plan_hdr_texture_import(
                project,
                ProjectEntryRef::Project { id: project },
                cell_project::ProjectImportFile {
                    name: "Recover.hdr".into(),
                    bytes: bytes(),
                },
            )
            .unwrap();
        let outcome = controller.import_hdr_texture_request(request);
        assert!(
            super::super::tests::drain_scene_tasks(&mut controller, outcome)
                .iter()
                .all(|r| r.error_code.is_none())
        );
    })
}
#[test]
fn hdr_recovery_definite_cleanup_releases_owner_and_never_modifies_author() {
    pollster::block_on(async {
        let (_dir, mut controller) =
            super::super::tests::controller_fixture("HdrRecoverCleanup");
        let owner = retained(&mut controller, false).await;
        let before = owner.session.history_state().unwrap();
        let outcome = controller.verify_hdr_import_result();
        assert!(
            super::super::tests::drain_scene_tasks(&mut controller, outcome)
                .iter()
                .all(|r| r.error_code.is_none())
        );
        assert!(!controller.has_hdr_import_recovery());
        assert_eq!(owner.session.history_state().unwrap(), before);
        assert!(owner.session.current_catalog().unwrap().assets.is_empty());
    })
}
#[test]
fn hdr_recovery_dirty_and_wrong_same_path_identity_keep_owner_conservatively() {
    pollster::block_on(async {
        let (_dir, mut controller) = super::super::tests::controller_fixture("HdrRecoverDirty");
        let owner = retained(&mut controller, true).await;
        let mut wrong = owner.witness.as_ref().unwrap().clone();
        wrong.texture.asset = cell_id::SystemIdGenerator.generate();
        assert!(recovery::catalog_membership(&owner, &wrong, &owner.session).is_err());
        let project = owner.project;
        let material = cell_3d::asset::AssetDocument::new(cell_3d::asset::AssetData::Material(
            cell_3d::asset::MaterialAsset {
                model: cell_3d::asset::MaterialModel::Pbr {
                    base_color: [1.; 4],
                    metallic: 0.,
                    roughness: 0.5,
                    emissive: [0.; 3],
                    normal_scale: 1.,
                    occlusion_strength: 1.,
                    extensions: Default::default(),
                },
                alpha: cell_3d::asset::AlphaMode::Opaque,
                double_sided: false,
                textures: vec![],
            },
        ));
        owner
            .session
            .execute_command(
                ProjectCommand::ImportFiles {
                    destination: ProjectEntryRef::Project { id: project },
                    files: vec![cell_project::ProjectImportFile {
                        name: "Dirty.cellmaterial".into(),
                        bytes: material.encode().unwrap(),
                    }],
                },
                "创建待编辑材质".into(),
            )
            .await
            .unwrap();
        let catalog = owner.session.current_catalog().unwrap();
        let asset = catalog
            .assets
            .values()
            .find(|asset| asset.kind == db::AssetKind::Material)
            .unwrap()
            .id;
        let revision = cell_project::ProjectRevision::new(
            owner
                .session
                .current_explorer_snapshot()
                .unwrap()
                .generation,
        );
        let author = owner
            .session
            .read_author_document(
                cell_project::ProjectAuthorDocumentRequest {
                    project,
                    asset,
                    expected_project_revision: revision,
                    max_bytes: 1024 * 1024,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        let request = asset_preview::material_inspector::MaterialApplyRequest {
            version: asset_preview::material_inspector::MaterialAuthorVersion {
                project,
                asset,
                project_revision: revision,
                author_revision: author.document.revision,
            },
            target: scene_editor::ThreeDResourceAdapter::material_root_ref(asset),
            parameters: cell_3d::asset::PbrBaseParameters {
                base_color: [1.; 4],
                metallic: 0.,
                roughness: 0.2,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
            },
        };
        let plan = request
            .prepare(
                owner.session.as_ref(),
                cell_id::SystemIdGenerator.generate(),
                "未保存作者修改".into(),
                OperationContext::default(),
            )
            .await
            .unwrap()
            .unwrap();
        owner.session.apply_prepared(plan).await.unwrap();
        let before = owner.session.history_state().unwrap();
        let error = recovery::verify(
            &owner,
            &owner.session,
            &OperationContext::default().with_budget(128 * 1024 * 1024),
        )
        .await
        .err()
        .expect("dirty must preserve original owner");
        assert!(error.to_string().contains("未保存"));
        let recovery = controller.recover_hdr_publication_and_reset_history();
        assert_eq!(
            recovery.error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::RecoveryRequired
            ))
        );
        assert!(!controller.has_pending_operation());
        assert_eq!(owner.session.history_state().unwrap(), before);
        assert!(controller.has_hdr_import_recovery());
        owner
            .session
            .execute_command(ProjectCommand::SaveAll, "显式保存作者修改".into())
            .await
            .unwrap();
        let saved_history = owner.session.history_state().unwrap();
        assert!(saved_history.can_undo);
        assert!(!owner.session.has_unsaved_author_changes().unwrap());
        let outcome = controller.verify_hdr_import_result();
        let replies = super::super::tests::drain_scene_tasks(&mut controller, outcome);
        assert!(
            replies.iter().all(|r| r.error_code.is_none()),
            "{replies:?}"
        );
        assert_eq!(owner.session.history_state().unwrap(), saved_history);
        assert!(!controller.has_hdr_import_recovery());
    })
}
#[test]
fn hdr_recovery_missing_outputs_cancel_and_explicit_reopen_are_conservative() {
    pollster::block_on(async {
        let (dir, mut controller) = super::super::tests::controller_fixture("HdrRecoverReopen");
        let owner = retained(&mut controller, false).await;
        owner
            .session
            .execute_command(
                ProjectCommand::CreateFolder {
                    parent: ProjectEntryRef::Project { id: owner.project },
                    name: "HeadMoved".into(),
                },
                "推进完整Head".into(),
            )
            .await
            .unwrap();
        controller.hdr_imports.retained = None;
        let owner = Arc::try_unwrap(owner).ok().unwrap();
        let mut owner = RetainedHdrImport {
            unknown_write: true,
            ..owner
        };
        let error = recovery::verify(&owner, &owner.session, &OperationContext::default())
            .await
            .err()
            .unwrap();
        assert!(
            matches!(
                error.code(),
                ProjectSessionErrorCode::NotFound | ProjectSessionErrorCode::RecoveryRequired
            ),
            "{error}"
        );
        assert!(owner.session.current_catalog().unwrap().assets.is_empty());
        owner.witness = None;
        assert!(
            recovery::verify(&owner, &owner.session, &OperationContext::default())
                .await
                .is_err()
        );
        owner.job.cancel(owner.session.as_ref()).await.unwrap();
        let owner = retained(&mut controller, true).await;
        let context = OperationContext::default();
        context.cancellation.cancel();
        assert!(
            recovery::verify(&owner, &owner.session, &context)
                .await
                .is_err()
        );
        assert!(controller.has_hdr_import_recovery());
        let denied: ProjectSessionHandle = Arc::new(RecoveryReadPort {
            inner: owner.session.clone(),
            fault: false,
            deny: true,
            callback: None,
        });
        assert_eq!(
            recovery::catalog_membership(&owner, owner.witness.as_ref().unwrap(), &denied)
                .unwrap_err()
                .code(),
            ProjectSessionErrorCode::PermissionDenied
        );
        let faulty: ProjectSessionHandle = Arc::new(RecoveryReadPort {
            inner: owner.session.clone(),
            fault: true,
            deny: false,
            callback: None,
        });
        controller.hdr_imports.retained = None;
        let owner = Arc::try_unwrap(owner).ok().unwrap();
        let owner = Arc::new(RetainedHdrImport {
            session: faulty,
            ..owner
        });
        assert!(
            recovery::catalog_membership(
                &owner,
                owner.witness.as_ref().unwrap(),
                &owner.session
            )
            .is_err()
        );
        controller.hdr_imports.retained = Some(owner.clone());
        let commands = crate::command::CellEditorCommandRegistry::new();
        use crate::command::{
            CellEditorCommand, CellEditorCommandContext, CellEditorCommandExecution,
            ProjectSelectionPurpose,
        };
        assert!(matches!(
            commands.execute(
                CellEditorCommand::ReopenHdrReadOnly,
                CellEditorCommandContext::default(),
                &mut controller
            ),
            CellEditorCommandExecution::NeedsProjectSelection(ProjectSelectionPurpose::Open)
        ));
        let context = CellEditorCommandContext {
            open_project: Some(ProjectSelection::NativePath(
                dir.path()
                    .join("HdrRecoverReopen.cell")
                    .to_string_lossy()
                    .into_owned(),
            )),
            ..Default::default()
        };
        let CellEditorCommandExecution::Completed(outcome) = commands.execute(
            CellEditorCommand::ReopenHdrReadOnly,
            context,
            &mut controller,
        ) else {
            panic!("explicit selected project must open")
        };
        let replies = super::super::tests::drain_scene_tasks(&mut controller, outcome);
        assert!(
            replies.iter().all(|r| r.error_code.is_none()),
            "{replies:?}"
        );
        assert_eq!(
            controller.session.as_ref().unwrap().access_mode().unwrap(),
            ProjectAccessMode::ReadOnly
        );
        assert!(!Arc::ptr_eq(
            &owner.session,
            controller.session.as_ref().unwrap()
        ));
        let outcome = controller.verify_hdr_import_result();
        let replies = super::super::tests::drain_scene_tasks(&mut controller, outcome);
        assert!(
            replies.iter().all(|r| r.error_code.is_none()),
            "{replies:?}"
        );
        assert!(!controller.has_hdr_import_recovery());
        drop(owner);
        drop(denied);
        let outcome = controller.open_project(ProjectSelection::NativePath(
            dir.path()
                .join("HdrRecoverReopen.cell")
                .to_string_lossy()
                .into_owned(),
        ));
        let replies = super::super::tests::drain_scene_tasks(&mut controller, outcome);
        assert!(
            replies.iter().all(|r| r.error_code.is_none()),
            "{replies:?}"
        );
        assert_eq!(
            controller.session.as_ref().unwrap().access_mode().unwrap(),
            ProjectAccessMode::Writable
        );
        let project = controller.current_project_id().unwrap();
        let request = controller
            .plan_hdr_texture_import(
                project,
                ProjectEntryRef::Project { id: project },
                cell_project::ProjectImportFile {
                    name: "AfterRecover.hdr".into(),
                    bytes: bytes(),
                },
            )
            .unwrap();
        let outcome = controller.import_hdr_texture_request(request);
        assert!(
            super::super::tests::drain_scene_tasks(&mut controller, outcome)
                .iter()
                .all(|r| r.error_code.is_none())
        );
    })
}
#[test]
fn hdr_recovery_explicit_writer_menu_calls_original_port_once_then_consumes_verification() {
    pollster::block_on(async {
        let (_dir, mut controller) =
            super::super::tests::controller_fixture("HdrRecoverWriterMenu");
        let owner = retained(&mut controller, true).await;
        controller.hdr_imports.retained = None;
        let owner = Arc::try_unwrap(owner).ok().unwrap();
        let callback = Arc::new(RecoveryCallback {
            completed: std::sync::atomic::AtomicBool::new(false),
            calls: std::sync::atomic::AtomicUsize::new(0),
            deny: std::sync::atomic::AtomicBool::new(true),
            expected: owner.job.revision(),
        });
        let original: ProjectSessionHandle = Arc::new(RecoveryReadPort {
            inner: owner.session.clone(),
            fault: true,
            deny: false,
            callback: Some(callback.clone()),
        });
        let owner = Arc::new(RetainedHdrImport {
            session: original.clone(),
            ..owner
        });
        controller.session = Some(original);
        controller.hdr_imports.retained = Some(owner.clone());
        let outcome = controller.verify_hdr_import_result();
        assert!(
            super::super::tests::drain_scene_tasks(&mut controller, outcome)
                .iter()
                .any(|r| r.error_code.is_some())
        );
        assert_eq!(
            callback.calls.load(Ordering::Acquire),
            0,
            "verify must never auto-recover"
        );
        assert!(controller.has_hdr_import_recovery());
        let registry = crate::command::CellEditorCommandRegistry::new();
        let history = owner.session.history_state().unwrap();
        let crate::command::CellEditorCommandExecution::Completed(denied) = registry.execute(
            crate::command::CellEditorCommand::RecoverHdrPublicationResetHistory,
            crate::command::CellEditorCommandContext::default(),
            &mut controller,
        ) else {
            panic!("explicit recovery must route original port")
        };
        let denied_replies = super::super::tests::drain_scene_tasks(&mut controller, denied);
        assert!(denied_replies.iter().any(|reply| reply.error_code
            == Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::PermissionDenied
            ))));
        assert_eq!(callback.calls.load(Ordering::Acquire), 0);
        assert_eq!(owner.session.history_state().unwrap(), history);
        assert!(controller.has_hdr_import_recovery());
        callback.deny.store(false, Ordering::Release);
        assert_eq!(
            crate::command::CellEditorCommand::RecoverHdrPublicationResetHistory.title(),
            "恢复 HDR 发布（重置撤销历史）"
        );
        let crate::command::CellEditorCommandExecution::Completed(outcome) = registry.execute(
            crate::command::CellEditorCommand::RecoverHdrPublicationResetHistory,
            crate::command::CellEditorCommandContext::default(),
            &mut controller,
        ) else {
            panic!("explicit menu must route original recovery intent")
        };
        let replies = super::super::tests::drain_scene_tasks(&mut controller, outcome);
        assert!(
            replies.iter().all(|r| r.error_code.is_none()),
            "{replies:?}"
        );
        assert!(replies.iter().any(|r| r.status.contains("重置")));
        assert_eq!(callback.calls.load(Ordering::Acquire), 1);
        assert!(!controller.has_hdr_import_recovery());
    })
}
#[test]
fn hdr_recovery_small_blocks_above_1024_spans_publish_and_verify() {
    pollster::block_on(async {
        let (_dir, mut controller) =
            super::super::tests::controller_fixture("HdrRecoverSmallBlocks");
        let mut source = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 4096\n".to_vec();
        for _ in 0..4096 {
            source.extend([128, 64, 32, 130]);
        }
        let owner = retained_source(&mut controller, true, source, Some(16)).await;
        let witness = owner.witness.as_ref().unwrap();
        let catalog = owner.session.current_catalog().unwrap();
        let role = catalog.revisions[&witness.record.revision.unwrap()]
            .blobs
            .iter()
            .find(|blob| blob.role == "content")
            .unwrap();
        let content = owner
            .session
            .read_resource_blob(
                cell_project::ProjectResourceBlobRequest {
                    project: owner.project,
                    asset: witness.record.asset,
                    revision: witness.record.revision.unwrap(),
                    role: "content".into(),
                    max_bytes: role.len,
                    expected_project_revision: None,
                },
                OperationContext::default(),
            )
            .await
            .unwrap();
        let record = cell_3d::import_record::ImportRecord::decode(&content.bytes).unwrap();
        assert!(record.sources[0].chunks.len() > 1024);
        assert!(record.sources[0].chunks.len() <= witness.max_output_blocks);
        let outcome = controller.verify_hdr_import_result();
        let results = super::super::tests::drain_scene_tasks(&mut controller, outcome);
        assert!(
            results.iter().all(|result| result.error_code.is_none()),
            "{results:?}"
        );
        assert!(!controller.has_hdr_import_recovery());
    })
}
#[test]
fn hdr_recovery_project_not_published_proof_releases_unknown_owner_without_replay() {
    pollster::block_on(async {
        let (_dir, mut controller) =
            super::super::tests::controller_fixture("HdrRecoverNotPublished");
        let owner = retained(&mut controller, false).await;
        controller.hdr_imports.retained = None;
        let owner = Arc::try_unwrap(owner).ok().unwrap();
        let owner = Arc::new(RetainedHdrImport {
            unknown_write: true,
            ..owner
        });
        controller.hdr_imports.retained = Some(owner.clone());
        let history = owner.session.history_state().unwrap();
        let outcome = controller.verify_hdr_import_result();
        let results = super::super::tests::drain_scene_tasks(&mut controller, outcome);
        assert!(
            results.iter().all(|result| result.error_code.is_none()),
            "{results:?}"
        );
        assert!(!controller.has_hdr_import_recovery());
        assert_eq!(owner.session.history_state().unwrap(), history);
        assert!(owner.session.current_catalog().unwrap().assets.is_empty());
        let project = owner.project;
        let request = controller
            .plan_hdr_texture_import(
                project,
                ProjectEntryRef::Project { id: project },
                cell_project::ProjectImportFile {
                    name: "AfterProof.hdr".into(),
                    bytes: bytes(),
                },
            )
            .unwrap();
        let outcome = controller.import_hdr_texture_request(request);
        assert!(
            super::super::tests::drain_scene_tasks(&mut controller, outcome)
                .iter()
                .all(|result| result.error_code.is_none())
        );
    })
}
#[test]
fn hdr_recovery_published_then_undo_is_not_a_not_published_proof() {
    pollster::block_on(async {
        let (_dir, mut controller) =
            super::super::tests::controller_fixture("HdrRecoverUndoProof");
        let owner = retained(&mut controller, true).await;
        owner
            .session
            .execute_command(ProjectCommand::Undo, "显式撤销已发布导入".into())
            .await
            .unwrap();
        let history = owner.session.history_state().unwrap();
        let outcome = controller.verify_hdr_import_result();
        let results = super::super::tests::drain_scene_tasks(&mut controller, outcome);
        assert!(
            results.iter().any(|result| result.error_code.is_some()),
            "{results:?}"
        );
        assert!(controller.has_hdr_import_recovery());
        assert_eq!(owner.session.history_state().unwrap(), history);
    })
}
#[test]
fn hdr_rejected_recovery_required_is_never_classified_as_definite_failure() {
    pollster::block_on(async {
        let (_dir, mut controller) =
            super::super::tests::controller_fixture("HdrRejectedRecovery");
        let owner = retained(&mut controller, false).await;
        controller.hdr_imports.retained = None;
        let owner = Arc::try_unwrap(owner).ok().unwrap();
        let session = owner.session.clone();
        let revision = cell_project::ProjectRevision::new(
            session.current_explorer_snapshot().unwrap().generation,
        );
        let history = session.history_state().unwrap();
        let result = cell_project::ProjectCommandResult {
            command_id: cell_id::SystemIdGenerator.generate(),
            status: ProjectCommandStatus::Rejected,
            revision,
            diff: cell_project::ProjectDiff::empty(revision, history),
            history,
            diagnostics: vec![cell_project::ProjectDiagnostic::new(
                ProjectErrorCode::RecoveryRequired,
                "PublishIncomplete",
            )],
        };
        let reply = super::async_tasks::finish_hdr_apply(
            &session,
            owner.job,
            owner.command.unwrap(),
            owner.witness,
            Ok(result),
            #[cfg(feature = "memory-authoring-test")]
            None,
        )
        .await;
        let HdrReply::Retained {
            job,
            unknown_write,
            witness,
            ..
        } = reply
        else {
            panic!("RecoveryRequired must retain, never cancel")
        };
        assert!(unknown_write);
        assert!(witness.is_some());
        job.cancel(session.as_ref()).await.unwrap();
    })
}
