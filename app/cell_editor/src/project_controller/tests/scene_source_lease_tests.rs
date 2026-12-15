//! Receipt authority is independent of Published revision and view residency.
use super::*;
use scene_editor::SceneSourceProvenance;

fn fixture(
    name: &str,
) -> (
    tempfile::TempDir,
    ProjectController,
    Arc<SceneResourceSnapshot>,
) {
    let (directory, mut controller, asset, _) = with_scene_assets(session_controller_fixture(name));
    open_scene_for_test(&mut controller, asset);
    controller.enable_scene_session_edits_for_test().unwrap();
    let cursor = controller.session.as_ref().unwrap().edit_cursor().unwrap();
    controller
        .scene
        .session_author_cursors
        .insert(asset, cursor);
    let retained = controller.scene.snapshot.clone().unwrap();
    (directory, controller, retained)
}

fn receipt(
    retained: &Arc<SceneResourceSnapshot>,
    cursor: Option<cell_project::ProjectEditCursor>,
) -> Arc<SceneResourceSnapshot> {
    let mut snapshot = (**retained).clone();
    let source = snapshot.provenance.as_mut().expect("real Scene provenance");
    let (saved_revision, fingerprint) = match &source.author {
        SceneSourceProvenance::Published {
            revision,
            content_hash,
        } => (Some(*revision), *content_hash),
        SceneSourceProvenance::Author {
            saved_revision,
            fingerprint,
            ..
        } => (*saved_revision, *fingerprint),
    };
    source.author = SceneSourceProvenance::Author {
        project_revision: snapshot.project_revision,
        document_revision: snapshot.author_revision,
        fingerprint,
        dirty: snapshot.author_dirty,
        saved_revision,
        author_cursor: cursor,
    };
    Arc::new(snapshot)
}

#[test]
fn fresh_author_receipt_at_same_published_revision_clears_refresh_and_installs() {
    let (_directory, mut controller, retained) = fixture("FreshSceneAuthorReceipt");
    let session = controller.session.as_ref().unwrap().clone();
    let cursor = session.edit_cursor().unwrap();
    let incoming = receipt(&retained, Some(cursor));
    controller.invalidate_scene_snapshot_only();
    let key = controller.scene_request_key().unwrap();
    let result = controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
        key,
        result: Ok(incoming.clone()),
    });
    assert!(result.error_code.is_none(), "{result:?}");
    assert!(controller.scene_error().is_none(), "{result:?}");
    assert!(Arc::ptr_eq(
        controller.scene.snapshot.as_ref().unwrap(),
        &incoming
    ));
    assert_eq!(controller.scene.session_cursor, Some(cursor));
    assert_eq!(
        session.edit_cursor().unwrap(),
        cursor,
        "reading must not author"
    );
    assert_eq!(
        controller.scene.snapshot.as_ref().unwrap().project_revision,
        retained.project_revision
    );
}

#[test]
fn stale_author_cursor_cannot_replace_last_picture_at_same_published_revision() {
    let (_directory, mut controller, retained) = fixture("StaleSceneAuthorReceipt");
    let session = controller.session.as_ref().unwrap().clone();
    let cursor = session.edit_cursor().unwrap();
    let incoming = receipt(&retained, Some(cursor));
    let accepted = pollster::block_on(session.accept_session_edit(
        cell_id::SystemIdGenerator.generate(),
        ProjectCommand::CreateFolder {
            parent: ProjectEntryRef::Project {
                id: retained.project,
            },
            name: "Later Author State".into(),
        },
        "advance author lease".into(),
        retained.project_revision,
        cursor,
    ))
    .unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    assert_eq!(accepted.published_revision, retained.project_revision);
    assert_eq!(accepted.to.seq, cursor.seq + 1);
    let history = session.history_state().unwrap();
    let key = controller.scene_request_key().unwrap();
    let result = controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
        key,
        result: Ok(incoming),
    });
    assert!(result.error_code.is_none(), "{result:?}");
    assert!(Arc::ptr_eq(
        controller.scene.snapshot.as_ref().unwrap(),
        &retained
    ));
    assert!(controller.scene.refresh_requested);
    assert!(
        controller.current_scene_snapshot().is_err(),
        "stale read must not authorize editing"
    );
    assert_eq!(session.edit_cursor().unwrap(), accepted.to);
    assert_eq!(
        session.history_state().unwrap(),
        history,
        "rejecting a read must not edit history"
    );
}

#[test]
fn unproven_receipt_cannot_replace_a_retained_author_view() {
    let (_directory, mut controller, retained) = fixture("UnprovenSceneAuthorReceipt");
    let incoming = receipt(&retained, None);
    let key = controller.scene_request_key().unwrap();
    let result = controller.apply_task_event(ProjectTaskEvent::SceneSnapshotLoaded {
        key,
        result: Ok(incoming),
    });
    assert!(result.error_code.is_none(), "{result:?}");
    assert!(Arc::ptr_eq(
        controller.scene.snapshot.as_ref().unwrap(),
        &retained
    ));
    assert_eq!(
        controller.scene.session_author_cursors.get(&key.scene),
        controller.scene.session_cursor.as_ref()
    );
}
