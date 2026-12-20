//! Current project registration; creation already published the complete baseline.
#[cfg(test)]
use super::*;
#[cfg(test)]
pub(super) async fn initialize_new_editor_project(
    session: &dyn ProjectSessionPort,
) -> Result<(), String> {
    crate::project_lifecycle_service::initialize_new_editor_project(session).await
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    #[test]
    fn current_editor_registration_does_not_publish_a_format_transaction() {
        pollster::block_on(async {
            let temp = tempfile::tempdir().unwrap();
            let provider =
                DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
            let session = crate::project_controller::document_project::create_v3_session(
                &provider,
                ProjectCreateRequest {
                    name: "Current".into(),
                    locator: Some(ProjectLocator::DesktopPath(
                        temp.path().join("Current.cell"),
                    )),
                },
            )
            .await
            .unwrap();
            let before = session.current_explorer_snapshot().unwrap().generation;
            let catalog = session.current_catalog().unwrap();
            let history = session.history_state().unwrap();
            initialize_new_editor_project(session.as_ref())
                .await
                .unwrap();
            assert_eq!(
                session.current_explorer_snapshot().unwrap().generation,
                before
            );
            assert_eq!(session.current_catalog().unwrap(), catalog);
            assert_eq!(session.history_state().unwrap(), history);
        });
    }
}
