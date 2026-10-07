//! Real Native writer leases: closing is not permission to discard author state.
use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::ProjectRevision;
use std::time::{Duration, Instant};

fn finish(
    controller: &mut ProjectController,
    initial: ProjectControllerOutcome,
) -> ProjectControllerOutcome {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut last = initial;
    while controller.has_pending_operation() {
        if let Some(outcome) = controller.poll_async() {
            last = outcome;
        }
        assert!(
            Instant::now() < deadline,
            "native lifecycle receipt timed out"
        );
        std::thread::yield_now();
    }
    last
}

fn accept_checkpoint(controller: &mut ProjectController) -> ProjectSessionHandle {
    let source = controller.session.as_ref().unwrap().clone();
    let project = source.manifest().project_id;
    let published = ProjectRevision::new(source.current_explorer_snapshot().unwrap().generation);
    let cursor = source.edit_cursor().unwrap();
    let accepted = pollster::block_on(source.accept_session_edit(
        SystemIdGenerator.generate(),
        ProjectCommand::CreateCheckpoint {
            message: "retirement proof".into(),
        },
        "checkpoint before detach".into(),
        published,
        cursor,
    ))
    .unwrap();
    assert_eq!(
        accepted.status,
        cell_project::ProjectSessionEditStatus::AcceptedInSession
    );
    assert!(
        !source
            .session_is_fully_published(project, accepted.to)
            .unwrap()
    );
    controller.record_session_accepted(project, source.clone(), &accepted);
    source
}

#[test]
fn clean_native_close_releases_writer_without_extra_poll_and_reopens_original_project() {
    let name = "NativeRetirementClean";
    let (temporary, mut controller) = tests::controller_fixture(name);
    let source = accept_checkpoint(&mut controller);
    let project = source.manifest().project_id;
    let cursor = source.edit_cursor().unwrap();
    let published = ProjectRevision::new(source.current_explorer_snapshot().unwrap().generation);
    let saved = pollster::block_on(source.save_all_session_edits(
        SystemIdGenerator.generate(),
        "save before close".into(),
        published,
        cursor,
    ))
    .unwrap();
    assert_eq!(saved.command.status, ProjectCommandStatus::Applied);
    assert!(source.session_is_fully_published(project, cursor).unwrap());
    controller.record_session_published(project, source.clone(), saved.saved_through);
    let saved_revision = saved.command.revision;
    let checkpoints = source.current_catalog().unwrap().checkpoints.clone();
    let weak = Arc::downgrade(&source);
    drop(source);

    let closed = controller.close_project();
    assert!(closed.error_code.is_none(), "{closed:?}");
    assert_eq!(
        weak.strong_count(),
        0,
        "a clean source must not need another poll to release"
    );
    let root = temporary.path().join(format!("{name}.cell"));
    let initial = controller.open_project(ProjectSelection::NativePath(
        root.to_string_lossy().into_owned(),
    ));
    let reopened = finish(&mut controller, initial);
    assert!(reopened.error_code.is_none(), "{reopened:?}");
    let current = controller.session.as_ref().unwrap();
    assert_eq!(current.manifest().project_id, project);
    assert_eq!(
        current.current_explorer_snapshot().unwrap().generation,
        saved_revision.value()
    );
    assert_eq!(current.current_catalog().unwrap().checkpoints, checkpoints);
}

#[test]
fn unpublished_native_close_reopens_the_original_authority_without_discard_or_publication() {
    let name = "NativeRetirementUnpublished";
    let (temporary, mut controller) = tests::controller_fixture(name);
    let source = accept_checkpoint(&mut controller);
    let project = source.manifest().project_id;
    let cursor = source.edit_cursor().unwrap();
    let before = source.current_explorer_snapshot().unwrap().generation;
    let weak = Arc::downgrade(&source);
    drop(source);

    let closed = controller.close_project();
    assert!(closed.error_code.is_none(), "{closed:?}");
    let original = weak
        .upgrade()
        .expect("unpublished source must remain rooted");
    assert_eq!(original.edit_cursor().unwrap(), cursor);
    assert_eq!(
        original.current_explorer_snapshot().unwrap().generation,
        before
    );
    assert!(
        !original
            .session_is_fully_published(project, cursor)
            .unwrap()
    );
    let root = temporary.path().join(format!("{name}.cell"));
    let initial = controller.open_project(ProjectSelection::NativePath(
        root.to_string_lossy().into_owned(),
    ));
    let reopened = finish(&mut controller, initial);
    assert!(reopened.error_code.is_none(), "{reopened:?}");
    // The provider's weak-session registry may reuse the retained writer.
    // Success must not mean a second authority or a published/discarded edit.
    let current = controller.session.as_ref().unwrap();
    assert!(ProjectSessionHandle::ptr_eq(current, &original));
    assert_eq!(current.edit_cursor().unwrap(), cursor);
    assert!(!current.session_is_fully_published(project, cursor).unwrap());
    assert_eq!(original.edit_cursor().unwrap(), cursor);
    assert_eq!(
        original.current_explorer_snapshot().unwrap().generation,
        before
    );
}
