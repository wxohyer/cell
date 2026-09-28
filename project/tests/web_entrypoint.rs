#![cfg(target_arch = "wasm32")]
use cell_project::*;
use db::AssetKind;
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test]
async fn web_current_entrypoint_and_policy_share_one_resource_session() {
    let registry = WebProjectSessionRegistry::open().await.unwrap();
    let session = registry
        .create_project(&format!("Entry {}", js_sys::Date::now()))
        .await
        .unwrap();
    let project = session.manifest().project_id;
    let policy = ProjectEntrypointPolicy {
        role: "main".into(),
        allowed_kinds: vec![
            AssetKind::Blueprint,
            AssetKind::Scene,
            AssetKind::Custom("ui".into()),
        ],
    };
    ProjectSessionAdapterPort::register_entrypoint_policy(session.as_ref(), policy.clone())
        .unwrap();
    let plan = ProjectSessionCommandPort::prepare_command(
        session.as_ref(),
        ProjectCommand::CreateAsset {
            parent: ProjectEntryRef::Project { id: project },
            name: "main.blueprint".into(),
            kind: AssetKind::Blueprint,
        },
        "创建入口".into(),
        session.revision().unwrap(),
    )
    .await
    .unwrap();
    let asset = plan.affected_assets()[0];
    assert_eq!(
        ProjectSessionCommandPort::apply_prepared(session.as_ref(), plan)
            .await
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    let plan = ProjectSessionCommandPort::prepare_command(
        session.as_ref(),
        ProjectCommand::SetEntrypoint {
            role: "main".into(),
            asset: Some(asset),
        },
        "设置入口".into(),
        session.revision().unwrap(),
    )
    .await
    .unwrap();
    ProjectSessionAdapterPort::register_entrypoint_policy(session.as_ref(), policy).unwrap();
    assert_eq!(
        ProjectSessionCommandPort::apply_prepared(session.as_ref(), plan)
            .await
            .unwrap()
            .status,
        ProjectCommandStatus::Applied
    );
    let query = || ProjectEntrypointQuery {
        project,
        expected_revision: session.revision().unwrap(),
        role: "main".into(),
    };
    let before = session.current_catalog().unwrap();
    let history = session.history_state().unwrap();
    let view = ProjectSessionQueryPort::query_entrypoint(session.as_ref(), query())
        .await
        .unwrap();
    assert_eq!(view.entry.unwrap().asset, asset);
    assert_eq!(view.policy_generation, 1);
    assert!(!session.manifest().entrypoints.contains_key("main"));
    assert_eq!(session.current_catalog().unwrap(), before);
    assert_eq!(session.history_state().unwrap(), history);
    assert_eq!(
        ProjectSessionCommandPort::execute_command_at_revision(
            session.as_ref(),
            ProjectCommand::Undo,
            "撤销入口".into(),
            session.revision().unwrap()
        )
        .await
        .unwrap()
        .status,
        ProjectCommandStatus::Applied
    );
    assert!(
        ProjectSessionQueryPort::query_entrypoint(session.as_ref(), query())
            .await
            .unwrap()
            .entry
            .is_none()
    );
}
