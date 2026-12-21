use super::*;
use asset_preview::material_inspector::{MaterialDefinitionApplyRequest, MaterialSubmissionResult};
use asset_preview::material_overlay::MaterialPreviewLease;
use cell_3d::asset::{AssetData, AssetDocument};
pub(crate) fn fixture(name: &str) -> (tempfile::TempDir, ProjectController, AssetId) {
    let (dir, mut controller, asset) = super::material_author_tests::fixture(name);
    controller.bind_material_definition_lease(MaterialPreviewLease {
        session_generation: controller.application_session_generation(),
        view_generation: 1,
    });
    assert!(controller.material_definition_baseline(asset).is_some());
    (dir, controller, asset)
}
/// Durable outcome-ticket tests start with an explicitly published import. Normal
/// editor tests above retain the accepted, unsaved session state from import.
pub(crate) fn published_fixture(name: &str) -> (tempfile::TempDir, ProjectController, AssetId) {
    let (dir, mut controller, asset) = fixture(name);
    let initial = controller.save_project();
    let results = drain_scene_tasks(&mut controller, initial);
    assert!(
        results.iter().all(|result| result.error_code.is_none()),
        "{results:?}"
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while controller.material_definition_baseline(asset).is_none() {
        controller.request_material_author(Some(asset));
        if let Some(result) = controller.poll_async() {
            assert!(result.error_code.is_none(), "{result:?}");
        }
        assert!(
            Instant::now() < deadline,
            "published material author did not reload"
        );
        std::thread::yield_now();
    }
    assert!(
        !controller
            .session
            .as_ref()
            .unwrap()
            .has_unsaved_author_changes()
            .unwrap()
    );
    (dir, controller, asset)
}
pub(crate) fn request(
    controller: &ProjectController,
    asset: AssetId,
    roughness: f64,
) -> MaterialDefinitionApplyRequest {
    let frame = controller.material_definition_frame(asset).unwrap();
    let author = frame.base.author.unwrap();
    let AssetData::Material(material) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!()
    };
    let mut definition = scene_editor::MaterialDefinitionEdit::from_material(&material).unwrap();
    definition.base.roughness = roughness;
    MaterialDefinitionApplyRequest {
        baseline: frame.baseline.unwrap().clone(),
        target: scene_editor::ThreeDResourceAdapter::material_root_ref(asset),
        definition,
        source_key: None,
        options_generation: frame.options_generation,
    }
}
#[test]
fn material_full_writer_without_renderproof_atomic_definition_and_unchanged_zero_history() {
    let (_dir, mut controller, asset) = fixture("MaterialFullWriter");
    let session = controller.session.clone().unwrap();
    let before = session.history_state().unwrap();
    let unchanged = request(&controller, asset, 0.5);
    let AssetData::Material(original) = AssetDocument::decode(
        &controller
            .cached_material_author(asset)
            .unwrap()
            .document
            .bytes,
    )
    .unwrap()
    .data
    else {
        panic!()
    };
    let original_roughness = original.model.base_parameters().unwrap().roughness;
    let mut unchanged = unchanged;
    unchanged.definition.base.roughness = original_roughness;
    assert!(unchanged.source_key.is_none());
    let initial = controller.apply_material_definition(unchanged);
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    assert_eq!(session.history_state().unwrap(), before);
    assert!(matches!(
        controller.take_material_definition_receipt().unwrap().1,
        MaterialSubmissionResult::NoChange
    ));
    let mut changed = request(&controller, asset, 0.27);
    changed.definition.alpha = cell_3d::asset::AlphaMode::Mask { cutoff: 0.3 };
    changed.definition.double_sided = true;
    let expected = changed.definition.clone();
    let initial = controller.apply_material_definition(changed);
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|result| result.error_code.is_none())
    );
    assert_eq!(
        session.history_state().unwrap().undo_len,
        before.undo_len + 1
    );
    assert!(matches!(
        controller.take_material_definition_receipt().unwrap().1,
        MaterialSubmissionResult::Applied
    ));
    let revision =
        cell_project::ProjectRevision::new(session.current_explorer_snapshot().unwrap().generation);
    let author = pollster::block_on(session.read_author_document(
        cell_project::ProjectAuthorDocumentRequest {
            project: session.manifest().project_id,
            asset,
            expected_project_revision: revision,
            max_bytes: 1024 * 1024,
        },
        OperationContext::default(),
    ))
    .unwrap();
    let AssetData::Material(actual) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!()
    };
    assert_eq!(
        scene_editor::MaterialDefinitionEdit::from_material(&actual).unwrap(),
        expected
    );
}
#[test]
fn material_full_writer_stale_lease_options_fingerprint_cursor_are_known_rejected() {
    let (_dir, mut controller, asset) = fixture("MaterialFullStale");
    let session = controller.session.clone().unwrap();
    let before = session.history_state().unwrap();
    for mode in 0..7 {
        let mut request = request(&controller, asset, 0.3);
        match mode {
            0 => request.baseline.lease.view_generation += 1,
            1 => request.options_generation += 1,
            2 => request.baseline.author_fingerprint = db::BlobId::for_bytes(b"wrong"),
            3 => request.baseline.version.author_revision += 1,
            4 => request.baseline.dirty = !request.baseline.dirty,
            5 => request.baseline.saved_revision = None,
            _ => {
                request.baseline.author_cursor = Some(cell_project::ProjectEditCursor {
                    session: cell_id::SystemIdGenerator.generate(),
                    seq: 999,
                })
            }
        };
        assert_eq!(
            controller.apply_material_definition(request).error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::RevisionConflict
            ))
        );
        assert_eq!(session.history_state().unwrap(), before);
    }
}
#[test]
fn material_full_writer_lost_applied_ticket_explicit_observation_without_replay() {
    pollster::block_on(async {
        let (_dir, mut controller, asset) = published_fixture("MaterialFullTicket");
        let session = controller.session.clone().unwrap();
        let request = request(&controller, asset, 0.31);
        let plan = request
            .prepare(
                session.as_ref(),
                cell_id::SystemIdGenerator.generate(),
                "real full definition".into(),
                OperationContext::default(),
            )
            .await
            .unwrap()
            .unwrap();
        let command = plan.preview().command_id;
        let ticket = plan.outcome_ticket().unwrap();
        assert_eq!(
            session.apply_prepared(plan).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        controller.workbench.active_document = None;
        controller.finish_material_author_apply(
            super::super::material_author::MaterialWriteRequest::Definition(Box::new(request)),
            session.clone(),
            super::super::material_author::MaterialWriteResult::Attempted {
                command,
                ticket: Some(ticket),
                result: Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Transport,
                    "lost actual apply",
                    "unknown",
                )),
            },
        );
        assert!(controller.has_unknown_material_write());
        assert!(matches!(
            controller.take_material_definition_receipt().unwrap().1,
            MaterialSubmissionResult::Unknown(_)
        ));
        let history = session.history_state().unwrap();
        let registry = crate::command::CellEditorCommandRegistry::new();
        let crate::command::CellEditorCommandExecution::Completed(initial) = registry.execute(
            crate::command::CellEditorCommand::VerifyMaterialWrite,
            crate::command::CellEditorCommandContext::default(),
            &mut controller,
        ) else {
            panic!("explicit Material verification command");
        };
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|result| result.error_code.is_none())
        );
        assert!(!controller.has_unknown_material_write());
        assert!(matches!(
            controller.take_material_definition_receipt().unwrap().1,
            MaterialSubmissionResult::Applied
        ));
        assert_eq!(session.history_state().unwrap(), history);
    })
}

#[test]
fn material_full_writer_actual_notapplied_ticket_and_unknown_no_retry() {
    pollster::block_on(async {
        let (_dir, mut controller, asset) = published_fixture("MaterialFullNotApplied");
        let session = controller.session.clone().unwrap();
        let request = request(&controller, asset, 0.2);
        let saved = request.clone();
        let plan = request
            .prepare(
                session.as_ref(),
                cell_id::SystemIdGenerator.generate(),
                "will conflict".into(),
                OperationContext::default(),
            )
            .await
            .unwrap()
            .unwrap();
        let command = plan.preview().command_id;
        let ticket = plan.outcome_ticket().unwrap();
        session
            .execute_command(
                ProjectCommand::CreateFolder {
                    parent: ProjectEntryRef::Project {
                        id: session.manifest().project_id,
                    },
                    name: "Concurrent".into(),
                },
                "advance Head".into(),
            )
            .await
            .unwrap();
        let rejected = session.apply_prepared(plan).await;
        assert!(!matches!(rejected,Ok(ref result)if result.status==ProjectCommandStatus::Applied));
        controller.finish_material_author_apply(
            super::super::material_author::MaterialWriteRequest::Definition(Box::new(request)),
            session.clone(),
            super::super::material_author::MaterialWriteResult::Attempted {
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
        assert!(controller.has_unknown_material_write());
        assert!(
            controller
                .material_definition_frame(asset)
                .unwrap()
                .base
                .pending
        );
        assert!(matches!(
            controller.take_material_definition_receipt().unwrap().1,
            MaterialSubmissionResult::Unknown(_)
        ));
        assert_eq!(
            controller.apply_material_definition(saved).error_code,
            Some(ProjectControllerErrorCode::Session(
                ProjectSessionErrorCode::RecoveryRequired
            ))
        );
        assert_eq!(session.history_state().unwrap(), history);
        assert!(
            controller.take_material_definition_receipt().is_none(),
            "rejected new attempt cannot replace original submitted feedback"
        );
        let initial = controller.verify_material_write();
        assert!(
            drain_scene_tasks(&mut controller, initial)
                .iter()
                .all(|result| result.error_code.is_none())
        );
        assert!(!controller.has_unknown_material_write());
        assert_eq!(session.history_state().unwrap(), history);
        assert!(matches!(
            controller.take_material_definition_receipt().unwrap().1,
            MaterialSubmissionResult::Rejected(_)
        ));
    })
}

#[test]
fn material_full_writer_late_applied_other_session_keeps_current_projection() {
    pollster::block_on(async {
        let (_old_dir, old, old_asset) = published_fixture("MaterialLateOld");
        let (_new_dir, mut current, asset) = fixture("MaterialLateCurrent");
        let session = old.session.clone().unwrap();
        let request = request(&old, old_asset, 0.23);
        let plan = request
            .prepare(
                session.as_ref(),
                cell_id::SystemIdGenerator.generate(),
                "late original apply".into(),
                OperationContext::default(),
            )
            .await
            .unwrap()
            .unwrap();
        let command = plan.preview().command_id;
        let ticket = plan.outcome_ticket().ok();
        let applied = session.apply_prepared(plan).await.unwrap();
        let baseline = current.material_definition_baseline(asset).unwrap().clone();
        let bytes = current
            .cached_material_author(asset)
            .unwrap()
            .document
            .bytes
            .clone();
        let history = current.session.as_ref().unwrap().history_state().unwrap();
        let revision = current.document_revision;
        let result = current.finish_material_author_apply(
            super::super::material_author::MaterialWriteRequest::Definition(Box::new(request)),
            session,
            super::super::material_author::MaterialWriteResult::Attempted {
                command,
                ticket,
                result: Ok(applied),
            },
        );
        assert!(result.error_code.is_none());
        assert_eq!(current.document_revision, revision);
        assert_eq!(current.material_definition_baseline(asset), Some(&baseline));
        assert_eq!(
            current
                .cached_material_author(asset)
                .unwrap()
                .document
                .bytes,
            bytes
        );
        assert_eq!(
            current.session.as_ref().unwrap().history_state().unwrap(),
            history
        );
        assert!(matches!(
            current.take_material_definition_receipt().unwrap().1,
            MaterialSubmissionResult::Applied
        ));
    });
}
