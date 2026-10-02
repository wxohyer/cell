#![cfg(target_arch = "wasm32")]
use cell_project::*;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
async fn web_settings_share_the_native_command_and_manifest_publication() {
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .create_project(&format!("Settings {}", js_sys::Date::now()))
        .await
        .unwrap();
    let project = session.manifest().project_id;
    let query = |revision| ProjectSettingsQuery {
        project,
        expected_revision: revision,
    };
    let view = session
        .query_project_settings(query(session.revision().unwrap()))
        .await
        .unwrap();
    assert!(!view.requires_upgrade);
    let mut settings = view.settings.clone();
    settings.name = "Web settings".into();
    settings.author = "Web".into();
    settings.icon = "presentation".into();
    let result = ProjectSessionCommandPort::execute_command_at_revision(
        session.as_ref(),
        ProjectCommand::UpdateProjectSettings {
            settings: settings.clone(),
            expected_manifest: view.manifest_hash,
        },
        "保存项目设置".into(),
        view.revision,
    )
    .await
    .unwrap();
    assert_eq!(
        result.status,
        ProjectCommandStatus::Applied,
        "{:?}",
        result.diagnostics
    );
    assert_eq!(result.revision.value(), view.revision.value() + 1);
    let saved = session
        .query_project_settings(query(result.revision))
        .await
        .unwrap();
    assert_eq!(saved.settings, settings);
    assert!(saved.external_settings.is_none());
    drop(session);
    drop(registry);
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .open_project(project, ProjectAccessMode::Writable)
        .await
        .unwrap();
    assert_eq!(
        session
            .query_project_settings(query(session.revision().unwrap()))
            .await
            .unwrap()
            .settings,
        settings
    );
}
