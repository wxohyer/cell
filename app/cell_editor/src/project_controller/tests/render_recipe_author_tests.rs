use super::*;
use asset_preview::render_recipe_inspector::*;
use cell_3d::render_recipe::*;

pub(crate) fn lease(controller: &ProjectController) -> RecipeViewLease {
    RecipeViewLease {
        session_generation: controller.application_session_generation(),
        view_generation: 1,
    }
}
pub(crate) fn read(controller: &mut ProjectController, asset: AssetId) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let lease = lease(controller);
        controller.request_render_recipe_author(Some(asset), lease);
        if let Some(result) = controller.poll_async() {
            #[cfg(feature = "memory-authoring-test")]
            let bounded_activation_retry = result.error_code
                == Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::Busy,
                ))
                && controller.authoring_activation_retry_scheduled();
            #[cfg(not(feature = "memory-authoring-test"))]
            let bounded_activation_retry = false;
            // A real recovery/read mutex can defer a newly rebound port's capability
            // probe. Let only its already scheduled bounded retry run; terminal Busy,
            // other errors, and exhausted activation budgets must still fail here.
            assert!(
                result.error_code.is_none() || bounded_activation_retry,
                "{result:?}"
            );
        }
        if controller
            .render_recipe_author_frame(asset)
            .is_some_and(|frame| frame.author.is_some() && !frame.pending)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "recipe author not ready: {:?}",
            controller
                .render_recipe_author_frame(asset)
                .and_then(|frame| frame.error)
        );
        std::thread::yield_now();
    }
}
pub(crate) fn fixture(name: &str) -> (tempfile::TempDir, ProjectController, AssetId) {
    let (dir, mut controller) = controller_fixture(name);
    let project = controller.current_project_id().unwrap();
    let initial = controller.scene_import_source_into(
        crate::gltf_source::GltfSource::self_contained(scene_test_glb(), "model.glb".into()),
        Some(ProjectEntryRef::Project { id: project }),
    );
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n".to_vec();
    bytes.extend([128, 64, 32, 130, 128, 16, 0, 133]);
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
    let initial = controller.import_hdr_texture_request(request);
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    create_recipe(dir, controller)
}

pub(crate) fn create_recipe(
    dir: tempfile::TempDir,
    mut controller: ProjectController,
) -> (tempfile::TempDir, ProjectController, AssetId) {
    let project = controller.current_project_id().unwrap();
    let initial = controller.create_asset(None, ProjectAssetTemplate::RenderRecipe);
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|result| result.error_code.is_none()),
        "{outcomes:?}"
    );
    let asset = controller
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|asset| asset.kind == scene_editor::render_recipe_asset_kind())
        .unwrap()
        .id;
    let initial = controller.open_document(project, asset);
    drain_scene_tasks(&mut controller, initial);
    read(&mut controller, asset);
    (dir, controller, asset)
}
/// Explicit published baseline for durable-ticket/recovery and second-reader tests.
pub(crate) fn publish_fixture(controller: &mut ProjectController, asset: AssetId) {
    let initial = controller.save_project();
    let outcomes = drain_scene_tasks(controller, initial);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    read(controller, asset);
}
async fn apply_request(
    controller: &ProjectController,
    request: &RecipeApplyRequest,
) -> super::super::render_recipe_author::RecipeWriteResult {
    use super::super::render_recipe_author::RecipeWriteResult;
    let session = controller.session.as_ref().unwrap();
    #[cfg(feature = "memory-authoring-test")]
    if controller.scene.authoring_mode == ProjectAuthoringMode::Session {
        let command = cell_id::SystemIdGenerator.generate();
        let cursor = controller
            .render_recipe_author
            .key
            .as_ref()
            .unwrap()
            .cursor
            .unwrap();
        let plan = super::super::render_recipe_author::prepare_recipe_session_request(
            session.as_ref(),
            request,
            cursor,
            command,
        )
        .await
        .unwrap()
        .unwrap();
        return RecipeWriteResult::SessionAttempted {
            command,
            result: session.apply_prepared_session_edit(plan).await,
        };
    }
    let plan = request
        .prepare(
            session.as_ref(),
            cell_id::SystemIdGenerator.generate(),
            "confirm Recipe".into(),
            OperationContext::default(),
        )
        .await
        .unwrap()
        .unwrap();
    RecipeWriteResult::Attempted {
        command: plan.preview().command_id,
        ticket: plan.outcome_ticket().ok(),
        result: session.apply_prepared(plan).await,
    }
}
pub(crate) fn request(
    controller: &ProjectController,
    asset: AssetId,
    exposure: f32,
) -> RecipeApplyRequest {
    let frame = controller.render_recipe_author_frame(asset).unwrap();
    let author = frame.author.unwrap();
    let mut definition = RenderRecipeAsset::decode(&author.document.bytes)
        .unwrap()
        .definition();
    definition.settings.output.exposure_ev = exposure;
    definition.source = RecipeSource::Model {
        model: frame.models[0].reference,
    };
    definition.environment = RecipeEnvironment::Texture {
        texture: frame.environments[0].reference,
        mapping: RecipeEnvironmentMapping::EquirectangularLinearRec709Radiance,
    };
    RecipeApplyRequest {
        version: RecipeAuthorVersion {
            project: author.project,
            asset,
            project_revision: author.project_revision,
            author_revision: author.document.revision,
        },
        lease: frame.lease,
        options_generation: frame.options_generation,
        target: scene_editor::render_recipe_root_ref(asset),
        definition,
    }
}
#[test]
fn recipe_author_controller_full_definition_once_save_and_reopen() {
    let (dir, mut controller, asset) = fixture("RecipeAuthorRoundtrip");
    let session = controller.session.clone().unwrap();
    let before = session.history_state().unwrap();
    #[cfg(feature = "memory-authoring-test")]
    let original_cursor = session.author_cursor().unwrap().unwrap();
    #[cfg(feature = "memory-authoring-test")]
    let published_revision = session.current_explorer_snapshot().unwrap().generation;
    let requested = request(&controller, asset, 1.25);
    let definition = requested.definition.clone();
    let initial = controller.apply_render_recipe_author(requested);
    let results = drain_scene_tasks(&mut controller, initial);
    assert!(
        results.iter().all(|result| result.error_code.is_none()),
        "{results:?}"
    );
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before.undo_len + 1
    );
    #[cfg(feature = "memory-authoring-test")]
    {
        assert_eq!(
            session.author_cursor().unwrap().unwrap().seq,
            original_cursor.seq + 1
        );
        assert_eq!(
            session.current_explorer_snapshot().unwrap().generation,
            published_revision
        );
    }
    read(&mut controller, asset);
    let author = controller.cached_render_recipe_author(asset).unwrap();
    assert!(author.document.dirty);
    assert_eq!(
        RenderRecipeAsset::decode(&author.document.bytes)
            .unwrap()
            .definition(),
        definition
    );
    let history = session.history_state().unwrap();
    let unchanged = request(&controller, asset, 1.25);
    let initial = controller.apply_render_recipe_author(unchanged);
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|result| result.error_code.is_none()),
        "{outcomes:?}"
    );
    assert_eq!(session.history_state().unwrap(), history);
    assert!(matches!(
        controller.take_render_recipe_author_receipt().unwrap().2,
        RecipeSubmissionResult::NoChange
    ));
    let initial = controller.save_project();
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    drop(controller);
    drop(session);
    let mut reopened = ProjectController::new();
    let initial = reopened
        .apply_startup(DesktopProjectStartup::parse(
            Some(dir.path().join("RecipeAuthorRoundtrip.cell").as_os_str()),
            None,
        ))
        .unwrap();
    drain_scene_tasks(&mut reopened, initial);
    let initial = reopened.open_document(reopened.current_project_id().unwrap(), asset);
    drain_scene_tasks(&mut reopened, initial);
    read(&mut reopened, asset);
    assert_eq!(
        RenderRecipeAsset::decode(
            &reopened
                .cached_render_recipe_author(asset)
                .unwrap()
                .document
                .bytes
        )
        .unwrap()
        .definition(),
        definition
    );
}
#[test]
fn recipe_author_rejects_stale_view_options_and_author_without_transactions() {
    let (_dir, mut controller, asset) = fixture("RecipeAuthorStale");
    let session = controller.session.clone().unwrap();
    let before = session.history_state().unwrap();
    for mode in 0..3 {
        let mut request = request(&controller, asset, 1.);
        match mode {
            0 => request.lease.view_generation += 1,
            1 => request.options_generation += 1,
            _ => request.version.author_revision += 1,
        };
        let result = controller.apply_render_recipe_author(request);
        assert_eq!(
            result.error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::RevisionConflict
            ))
        );
        assert_eq!(session.history_state().unwrap(), before);
    }
}

#[test]
#[cfg(feature = "memory-authoring-test")]
fn recipe_author_frozen_cursor_rejects_an_unrelated_unsaved_edit_without_rebase() {
    pollster::block_on(async {
        let (_dir, mut controller, asset) = fixture("RecipeFrozenCursor");
        let session = controller.session.clone().unwrap();
        let request = request(&controller, asset, 1.);
        let cursor = controller
            .render_recipe_author
            .key
            .as_ref()
            .unwrap()
            .cursor
            .unwrap();
        let before = controller
            .cached_render_recipe_author(asset)
            .unwrap()
            .document
            .clone();
        let plan = session
            .prepare_session_edit(
                cell_id::SystemIdGenerator.generate(),
                ProjectCommand::CreateFolder {
                    parent: ProjectEntryRef::Project {
                        id: request.version.project,
                    },
                    name: "Concurrent unsaved".into(),
                },
                "Advance author cursor only".into(),
                request.version.project_revision,
                cursor,
            )
            .await
            .unwrap();
        let accepted = session.apply_prepared_session_edit(plan).await.unwrap();
        assert_eq!(
            accepted.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession
        );
        assert_eq!(
            accepted.published_revision,
            request.version.project_revision
        );
        let history = session.history_state().unwrap();
        let error = super::super::render_recipe_author::prepare_recipe_session_request(
            session.as_ref(),
            &request,
            cursor,
            cell_id::SystemIdGenerator.generate(),
        )
        .await
        .err()
        .expect("the original cursor must remain binding");
        assert_eq!(error.code(), ProjectSessionErrorCode::RevisionConflict);
        assert_eq!(
            controller.apply_render_recipe_author(request).error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::RevisionConflict
            )),
        );
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(
            controller
                .cached_render_recipe_author(asset)
                .unwrap()
                .document,
            before
        );
    });
}

#[test]
fn recipe_author_late_applied_is_consumed_and_unknown_apply_is_not_rejected_or_retried() {
    pollster::block_on(async {
        let (_dir, mut controller, asset) = fixture("RecipeLateAndUnknown");
        let session = controller.session.clone().unwrap();
        let before = session.history_state().unwrap();
        let request = request(&controller, asset, 1.5);
        let version = request.version;
        let lease = request.lease;
        let mut applied = apply_request(&controller, &request).await;
        #[cfg(feature = "memory-authoring-test")]
        if let super::super::render_recipe_author::RecipeWriteResult::SessionAttempted {
            result: Ok(accepted),
            ..
        } = &mut applied
        {
            // An accepted author edit stays successful even if recovery persistence warns.
            accepted
                .diagnostics
                .push(cell_project::ProjectDiagnostic::new(
                    ProjectErrorCode::RecoveryRequired,
                    "accepted; recovery checkpoint needs attention",
                ));
        }
        controller.active_document = None;
        let result =
            controller.finish_render_recipe_author_apply(version, lease, session.clone(), applied);
        assert!(result.error_code.is_none());
        assert!(!controller.has_unknown_render_recipe_write());
        assert_eq!(
            session.history_state().unwrap().undo_len,
            before.undo_len + 1
        );
        assert!(matches!(
            controller.take_render_recipe_author_receipt().unwrap().2,
            RecipeSubmissionResult::Applied
        ));
        controller.active_document = Some((asset, EditorKind::RenderRecipe));
        read(&mut controller, asset);
        let request = self::request(&controller, asset, 2.);
        let version = request.version;
        let lease = request.lease;
        let lost = ProjectSessionPortError::new(
            ProjectSessionErrorCode::Transport,
            "injected lost reply",
            "unknown",
        );
        #[cfg(feature = "memory-authoring-test")]
        let unknown = super::super::render_recipe_author::RecipeWriteResult::SessionAttempted {
            command: cell_id::SystemIdGenerator.generate(),
            result: Err(lost),
        };
        #[cfg(not(feature = "memory-authoring-test"))]
        let unknown = super::super::render_recipe_author::RecipeWriteResult::Attempted {
            command: cell_id::SystemIdGenerator.generate(),
            ticket: None,
            result: Err(lost),
        };
        let result =
            controller.finish_render_recipe_author_apply(version, lease, session.clone(), unknown);
        assert!(result.error_code.is_some());
        assert!(controller.has_unknown_render_recipe_write());
        assert!(matches!(
            controller.take_render_recipe_author_receipt().unwrap().2,
            RecipeSubmissionResult::Unknown(_)
        ));
        let history = session.history_state().unwrap();
        #[cfg(feature = "memory-authoring-test")]
        {
            assert!(!controller.can_recover_render_recipe_write());
            assert_eq!(
                controller
                    .recover_render_recipe_write_and_reset_history()
                    .error_code,
                Some(ProjectControllerErrorCode::Session(
                    ProjectSessionErrorCode::RecoveryRequired
                ))
            );
        }
        assert_eq!(
            controller.apply_render_recipe_author(request).error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::RecoveryRequired
            ))
        );
        assert_eq!(session.history_state().unwrap(), history);
    });
}

#[test]
fn recipe_author_readonly_frame_and_apply_share_formal_permission_boundary() {
    let (dir, mut owner, asset) = fixture("RecipeReadOnly");
    publish_fixture(&mut owner, asset);
    let mut reader = ProjectController::new();
    let initial = reader
        .apply_startup(DesktopProjectStartup::parse(
            Some(dir.path().join("RecipeReadOnly.cell").as_os_str()),
            Some(std::ffi::OsStr::new("read-only")),
        ))
        .unwrap();
    drain_scene_tasks(&mut reader, initial);
    let initial = reader.open_document(reader.current_project_id().unwrap(), asset);
    drain_scene_tasks(&mut reader, initial);
    read(&mut reader, asset);
    assert!(!reader.render_recipe_author_frame(asset).unwrap().writable);
    let before = reader.session.as_ref().unwrap().history_state().unwrap();
    let request = request(&reader, asset, 1.);
    assert_eq!(
        reader.apply_render_recipe_author(request).error_code,
        Some(ProjectControllerErrorCode::Session(
            ProjectSessionErrorCode::ReadOnly
        ))
    );
    assert_eq!(
        reader.session.as_ref().unwrap().history_state().unwrap(),
        before
    );
    drop(owner);
}

#[test]
fn recipe_author_explicit_outcome_ticket_observes_real_applied_without_replay() {
    pollster::block_on(async {
        let (_dir, mut controller, asset) = fixture("RecipeOutcomeApplied");
        publish_fixture(&mut controller, asset);
        let session = controller.session.clone().unwrap();
        let request = request(&controller, asset, 0.75);
        let version = request.version;
        let lease = request.lease;
        let prepared = request
            .prepare(
                session.as_ref(),
                cell_id::SystemIdGenerator.generate(),
                "实际确认但丢回复".into(),
                OperationContext::default(),
            )
            .await
            .unwrap()
            .unwrap();
        let command = prepared.preview().command_id;
        let ticket = prepared.outcome_ticket().unwrap();
        assert_eq!(
            session.apply_prepared(prepared).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        controller.finish_render_recipe_author_apply(
            version,
            lease,
            session.clone(),
            super::super::render_recipe_author::RecipeWriteResult::Attempted {
                command,
                ticket: Some(ticket),
                result: Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Transport,
                    "lost response",
                    "unknown",
                )),
            },
        );
        assert!(controller.has_unknown_render_recipe_write());
        let history = session.history_state().unwrap();
        let commands = crate::command::CellEditorCommandRegistry::new();
        let crate::command::CellEditorCommandExecution::Completed(initial) = commands.execute(
            crate::command::CellEditorCommand::VerifyRenderRecipeWrite,
            crate::command::CellEditorCommandContext::default(),
            &mut controller,
        ) else {
            panic!("explicit verification intent")
        };
        let results = drain_scene_tasks(&mut controller, initial);
        assert!(
            results.iter().all(|result| result.error_code.is_none()),
            "{results:?}"
        );
        assert!(!controller.has_unknown_render_recipe_write());
        assert_eq!(session.history_state().unwrap(), history);
        assert!(matches!(
            controller.take_render_recipe_author_receipt().unwrap().2,
            RecipeSubmissionResult::Applied
        ));
        read(&mut controller, asset);
        assert_eq!(
            RenderRecipeAsset::decode(
                &controller
                    .cached_render_recipe_author(asset)
                    .unwrap()
                    .document
                    .bytes
            )
            .unwrap()
            .settings
            .output
            .exposure_ev,
            0.75
        );
    });
}
#[test]
fn recipe_author_explicit_ticket_not_applied_releases_owner_without_replay() {
    pollster::block_on(async {
        let (_dir, mut controller, asset) = fixture("RecipeOutcomeNotApplied");
        publish_fixture(&mut controller, asset);
        let session = controller.session.clone().unwrap();
        let request = request(&controller, asset, 1.);
        let version = request.version;
        let lease = request.lease;
        let prepared = request
            .prepare(
                session.as_ref(),
                cell_id::SystemIdGenerator.generate(),
                "stale candidate".into(),
                OperationContext::default(),
            )
            .await
            .unwrap()
            .unwrap();
        let command = prepared.preview().command_id;
        let ticket = prepared.outcome_ticket().unwrap();
        session
            .execute_command(
                ProjectCommand::CreateFolder {
                    parent: ProjectEntryRef::Project {
                        id: version.project,
                    },
                    name: "Concurrent".into(),
                },
                "并发推进基线".into(),
            )
            .await
            .unwrap();
        let result = session.apply_prepared(prepared).await;
        assert!(!matches!(result,Ok(ref result) if result.status==ProjectCommandStatus::Applied));
        controller.finish_render_recipe_author_apply(
            version,
            lease,
            session.clone(),
            super::super::render_recipe_author::RecipeWriteResult::Attempted {
                command,
                ticket: Some(ticket),
                result: Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Transport,
                    "lost rejection",
                    "unknown",
                )),
            },
        );
        let history = session.history_state().unwrap();
        let initial = controller.verify_render_recipe_write();
        let results = drain_scene_tasks(&mut controller, initial);
        assert!(
            results.iter().all(|result| result.error_code.is_none()),
            "{results:?}"
        );
        assert!(!controller.has_unknown_render_recipe_write());
        assert_eq!(session.history_state().unwrap(), history);
        assert!(matches!(
            controller.take_render_recipe_author_receipt().unwrap().2,
            RecipeSubmissionResult::Rejected(_)
        ));
    });
}

#[test]
fn recipe_late_applied_other_session_preserves_current_author_projection() {
    pollster::block_on(async {
        let (_old_dir, old, old_asset) = fixture("RecipeLateOriginalSession");
        let (_new_dir, mut current, asset) = fixture("RecipeLateCurrentSession");
        let session = old.session.clone().unwrap();
        let request = request(&old, old_asset, 0.4);
        let version = request.version;
        let lease = request.lease;
        let applied = apply_request(&old, &request).await;
        let before = current
            .cached_render_recipe_author(asset)
            .unwrap()
            .document
            .bytes
            .clone();
        let baseline = current.recipe_preview_baseline(asset).unwrap();
        let revision = current.document_revision;
        let history = current.session.as_ref().unwrap().history_state().unwrap();
        let result = current.finish_render_recipe_author_apply(version, lease, session, applied);
        assert!(result.error_code.is_none());
        assert_eq!(current.document_revision, revision);
        assert_eq!(current.recipe_preview_baseline(asset), Some(baseline));
        assert!(
            before.ptr_eq(
                &current
                    .cached_render_recipe_author(asset)
                    .unwrap()
                    .document
                    .bytes
            )
        );
        assert_eq!(
            current.session.as_ref().unwrap().history_state().unwrap(),
            history
        );
        let receipt = current.take_render_recipe_author_receipt().unwrap();
        assert_eq!(receipt.0, version);
        assert_eq!(receipt.1, lease);
        assert!(matches!(receipt.2, RecipeSubmissionResult::Applied));
    });
}

#[test]
fn recipe_author_capability_text_is_explicit_for_the_current_build_without_author_changes() {
    let (_dir, controller, asset) = fixture("RecipeCapabilityText");
    let frame = controller.render_recipe_author_frame(asset).unwrap();
    let author = frame.author.unwrap().document.bytes.clone();
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    #[cfg(feature = "pathtrace")]
    {
        assert!(frame.capability.contains("降噪 Off"));
        assert!(frame.capability.contains("OIDN") && frame.capability.contains("不在界面执行"));
    }
    #[cfg(not(feature = "pathtrace"))]
    {
        assert!(frame.capability.contains("本构建未提供光追（Trace）预览"));
        assert!(frame.capability.contains("仅保存"));
    }
    assert_eq!(
        controller
            .cached_render_recipe_author(asset)
            .unwrap()
            .document
            .bytes,
        author
    );
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        history
    );
}
