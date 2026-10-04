//! Current project registration; creation already published the complete baseline.
use super::*;
pub(super) async fn initialize_new_editor_project(
    session: &dyn ProjectSessionPort,
) -> Result<(), String> {
    register_session_adapters(session)?;
    let catalog = session.current_catalog().map_err(|e| e.to_string())?;
    if catalog.format_generation != db::CELL_FORMAT_GENERATION || catalog.schema_version != 1 {
        return Err("新项目不是当前格式基线".into());
    }
    if !catalog.assets.is_empty() || !catalog.retired_assets.is_empty() {
        return Err("新项目初始化收到非空资源目录".into());
    }
    Ok(())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use cell_project::ProjectStoreProvider;
    #[test]
    fn current_editor_registration_does_not_publish_a_format_transaction() {
        pollster::block_on(async {
            let temp = tempfile::tempdir().unwrap();
            let provider =
                DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
            let session = provider
                .create_project(ProjectCreateRequest {
                    name: "Current".into(),
                    locator: Some(ProjectLocator::DesktopPath(
                        temp.path().join("Current.cell"),
                    )),
                })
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
