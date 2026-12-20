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


