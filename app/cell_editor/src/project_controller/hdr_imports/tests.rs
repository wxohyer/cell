//! HDR 导入流程基础单元测试。

use super::*;

// HDR staged imports need begin_import and project-wide history. The selected
// document port has neither. Use a real import-capable session for the sender.
pub(super) async fn import_controller(name: &str) -> (tempfile::TempDir, ProjectController) {
    use cell_project::{ProjectCreateRequest, ProjectLifecycleCommands, ProjectLifecycleRequest};

    let directory = tempfile::tempdir().unwrap();
    let mut controller = ProjectController::new();
    controller.set_isolated_user_state_provider_for_test(directory.path().join("user"));
    let provider = controller.provider.as_deref().unwrap();
    crate::session_api::configure_product_provider(provider).unwrap();
    let session = ProjectLifecycleCommands::trusted_local(provider)
        .execute(ProjectLifecycleRequest::create(ProjectCreateRequest {
            name: name.into(),
            locator: Some(cell_project::ProjectLocator::DesktopPath(
                directory.path().join(format!("{name}.cell")),
            )),
        }))
        .await
        .into_session()
        .unwrap();
    #[cfg(feature = "memory-authoring-test")]
    reference_receipt_fixture::configure(&session);
    let opened = controller.apply_task_event(ProjectTaskEvent::ProjectOpened {
        session,
        projects: vec![],
        label: name.into(),
        browser_state: None,
        scene_tool_state: None,
        scene_tool_warning: None,
    });
    assert!(
        opened.model_changed && opened.error_code.is_none(),
        "{opened:?}"
    );
    (directory, controller)
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn hdr_direct_accepted_reply_never_cleans_up_or_overwrites_newer_author_history() {
    pollster::block_on(async {
        let (_dir, mut controller) = import_controller("HdrAcceptedLateReply").await;
        let project = controller.current_project_id().unwrap();
        let session = controller.session.clone().unwrap();
        let baseline = session.current_catalog().unwrap();
        let published = cell_project::ProjectRevision::new(
            session.current_explorer_snapshot().unwrap().generation,
        );
        let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
        bytes.extend([128, 64, 32, 130, 128, 16, 0, 133]);
        let request = controller
            .plan_hdr_texture_import(
                project,
                ProjectEntryRef::Project { id: project },
                cell_project::ProjectImportFile {
                    name: "Accepted.hdr".into(),
                    bytes,
                },
            )
            .unwrap();
        let job = ProjectHdrTextureImport::begin(
            session.as_ref(),
            request.options,
            request.target,
            published,
            OperationContext::default(),
        )
        .await
        .unwrap();
        let plan = job.prepare(session.as_ref(), &request.bytes).await.unwrap();
        let command = plan.preview().command_id;
        let accepted = session.apply_prepared(plan).await.unwrap();
        assert_eq!(accepted.command_id, command);
        assert_eq!(accepted.status, ProjectCommandStatus::AcceptedInSession);
        assert_eq!(accepted.revision, published);
        assert!(session.has_unsaved_author_changes().unwrap());
        // A definite acceptance is terminal success. Calling cancel here
        // would be invalid even though its Published revision did not move.
        let reply =
            super::async_tasks::finish_hdr_apply(&session, job, command, None, Ok(accepted), None)
                .await;
        assert!(matches!(&reply, HdrReply::Completed(result)
            if result.command_id == command
                && result.status == ProjectCommandStatus::AcceptedInSession));
        let receipt = match &reply {
            HdrReply::Completed(result) => result.clone(),
            _ => unreachable!("a definite acceptance must not enter cleanup"),
        };

        // A different project/view cannot consume this origin as its own.
        let (_other_dir, mut other) =
            super::super::tests::controller_fixture("HdrAcceptedOtherProject");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while other.document_directory.needs_poll() {
            if let Some(result) = other.poll_async() {
                assert!(result.error_code.is_none(), "{result:?}");
            }
            assert!(
                std::time::Instant::now() < deadline,
                "directory did not load"
            );
            std::thread::yield_now();
        }
        let other_session = other.session.clone().unwrap();
        let other_cursor = other_session.author_cursor().unwrap().unwrap();
        let documents = other_session.document_session().unwrap();
        let other_state = documents.state().unwrap();
        let other_manifest = documents
            .project_manifest(cell_project::ProjectDocumentSource::Author)
            .unwrap();
        let other_catalog = other_session.current_catalog().unwrap();
        assert_eq!(other_catalog.project_id, other_manifest.project_id);
        assert_eq!(other_catalog.project_name, other_manifest.name);
        assert_eq!(other_catalog.created_at, other_manifest.created_at);
        assert_eq!(other_catalog.updated_at, other_manifest.updated_at);
        let generation = controller.session_binding_generation;
        let stale = other.apply_task_event(ProjectTaskEvent::PackageImportCompleted {
            project,
            session: session.clone(),
            generation,
            label: "原导入".into(),
            result: Ok(receipt.clone()),
        });
        assert!(!stale.model_changed);
        let stale = other.finish_hdr_import(HdrTaskReply {
            project,
            session: session.clone(),
            generation,
            reply: HdrReply::Completed(receipt),
        });
        assert!(!stale.model_changed);
        assert_eq!(other_session.author_cursor().unwrap(), Some(other_cursor));
        assert_eq!(documents.state().unwrap(), other_state);
        assert_eq!(
            documents
                .project_manifest(cell_project::ProjectDocumentSource::Author)
                .unwrap(),
            other_manifest
        );
        assert_eq!(other_session.current_catalog().unwrap(), other_catalog);

        // The actual author has advanced to M (Undo). Consume the late N
        // notification without replaying its catalog, history, or cursor.
        let cursor = session.edit_cursor().unwrap();
        let undo = session
            .prepare_session_edit(
                cell_id::SystemIdGenerator.generate(),
                ProjectCommand::Undo,
                "Undo before import notification".into(),
                published,
                cursor,
            )
            .await
            .unwrap();
        let undone = session.apply_prepared_session_edit(undo).await.unwrap();
        assert_eq!(
            undone.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession
        );
        assert!(undone.history.can_redo);
        let current = session.edit_cursor().unwrap();
        let history = session.history_state().unwrap();
        let catalog = session.current_catalog().unwrap();
        assert_eq!(catalog.assets, baseline.assets);
        let result = controller.finish_hdr_import(HdrTaskReply {
            project,
            session: session.clone(),
            generation: controller.session_binding_generation,
            reply,
        });
        assert!(result.error_code.is_none(), "{result:?}");
        assert!(result.model_changed);
        assert!(result.status.contains("已被会话接受"));
        assert!(!result.status.contains("已保存"));
        assert!(!result.status.contains("已发布"));
        assert_eq!(controller.model.can_undo, history.can_undo);
        assert_eq!(controller.model.can_redo, history.can_redo);
        assert_eq!(controller.scene.session_cursor, Some(current));
        assert_eq!(session.edit_cursor().unwrap(), current);
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(session.current_catalog().unwrap(), catalog);
        assert_eq!(controller.document_revision, Some(published));
    });
}

#[cfg(feature = "memory-authoring-test")]
#[test]
fn hdr_unknown_author_reply_uses_original_binding_then_explicit_save() {
    pollster::block_on(async {
        let (_dir, mut controller) = import_controller("HdrUnknownApp").await;
        let project = controller.current_project_id().unwrap();
        let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
        bytes.extend([128, 64, 32, 130, 128, 16, 0, 133]);
        let request = controller
            .plan_hdr_texture_import(
                project,
                ProjectEntryRef::Project { id: project },
                cell_project::ProjectImportFile {
                    name: "Studio.hdr".into(),
                    bytes: bytes.clone(),
                },
            )
            .unwrap();
        let session = controller.session.clone().unwrap();
        let max_output_blocks = request.options.limits.max_output_blocks;
        let source_identity = request.options.source.clone();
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
        let original_cursor = session.edit_cursor().unwrap();
        let author_query = plan.author_result_query(1024 * 1024).unwrap();
        let witness = HdrWitness::from_preview(
            plan.preview(),
            source_identity,
            db::BlobId::for_bytes(&request.bytes),
            request.bytes.len() as u64,
            max_output_blocks,
        );
        let applied = session.apply_prepared(plan).await.unwrap();
        assert_eq!(applied.status, ProjectCommandStatus::AcceptedInSession);
        let accepted_cursor = session.edit_cursor().unwrap();
        let original_query = author_query.clone();
        // Only the notification is injected as lost; the author fact is real,
        // while no Saved publication has been requested.
        let outcome = controller.finish_hdr_import(HdrTaskReply {
            project,
            session: session.clone(),
            generation: controller.session_binding_generation,
            reply: HdrReply::Retained {
                job: Box::new(job),
                command: Some(command),
                message: "injected lost reply after real apply".into(),
                unknown_write: true,
                witness,
                author_cursor: Some(original_cursor),
                author_query: Some(author_query),
            },
        });
        assert!(outcome.error_code.is_some());
        assert!(controller.has_hdr_import_recovery());
        assert!(
            controller
                .hdr_import_recovery_status()
                .unwrap()
                .contains(&command.to_string())
        );
        assert_eq!(session.current_catalog().unwrap().assets.len(), 2);
        let before = session.history_state().unwrap();
        let request = controller
            .plan_hdr_texture_import(
                project,
                ProjectEntryRef::Project { id: project },
                cell_project::ProjectImportFile {
                    name: "Studio.hdr".into(),
                    bytes,
                },
            )
            .unwrap();
        assert!(
            controller
                .import_hdr_texture_request(request)
                .error_code
                .is_some()
        );
        assert_eq!(session.history_state().unwrap(), before);
        assert!(
            controller
                .hdr_imports
                .retained
                .as_ref()
                .unwrap()
                .unknown_write
        );
        let newer = session
            .prepare_session_edit(
                cell_id::SystemIdGenerator.generate(),
                ProjectCommand::CreateFolder {
                    parent: ProjectEntryRef::Project { id: project },
                    name: "NewerAuthorState".into(),
                },
                "Author edit after lost HDR notification".into(),
                applied.revision,
                accepted_cursor,
            )
            .await
            .unwrap();
        let newer = session.apply_prepared_session_edit(newer).await.unwrap();
        assert_eq!(
            newer.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession
        );
        let current = session.edit_cursor().unwrap();
        let latest_history = session.history_state().unwrap();
        assert!(latest_history.undo_len > before.undo_len);
        let original = session
            .query_command_result(&original_query, &OperationContext::default())
            .unwrap();
        assert!(
            matches!(original, cell_project::ProjectCommandResultState::Settled { fact, .. }
            if fact.command_id == command && fact.from == original_cursor && fact.to == accepted_cursor)
        );
        let verified = controller.verify_hdr_import_result();
        assert!(verified.error_code.is_none(), "{verified:?}");
        assert!(!controller.has_hdr_import_recovery());
        assert_eq!(session.edit_cursor().unwrap(), current);
        assert_eq!(session.history_state().unwrap(), latest_history);
        assert_eq!(controller.model.can_undo, latest_history.can_undo);
        assert_eq!(controller.model.can_redo, latest_history.can_redo);
        assert!(session.has_unsaved_author_changes().unwrap());
        let saved = session
            .save_all_session_edits(
                cell_id::SystemIdGenerator.generate(),
                "Explicit HDR save after acceptance reconciliation".into(),
                applied.revision,
                current,
            )
            .await
            .unwrap();
        assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
        assert_eq!(saved.saved_through, current);
        assert!(
            session
                .session_is_fully_published(project, current)
                .unwrap()
        );
    })
}
