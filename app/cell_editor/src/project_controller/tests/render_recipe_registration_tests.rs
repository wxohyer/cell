//! Formal App registration/import regression; no Recipe GUI or renderer is exercised.
use super::*;
use cell_3d::render_recipe::{RENDER_RECIPE_SCHEMA, RecipeSource, RenderRecipeAsset};
use cell_project::{ProjectAuthorDocument, ProjectAuthorDocumentRequest, ProjectRevision};
use cell_semantics::{SemanticActionRequest, SemanticName, SemanticValue};
use scene_editor::{render_recipe_asset_kind, render_recipe_root_ref};
use std::collections::BTreeMap;

fn author(controller: &ProjectController, asset: AssetId) -> ProjectAuthorDocument {
    let session = controller.session.as_ref().unwrap();
    pollster::block_on(session.read_author_document(
        ProjectAuthorDocumentRequest {
            project: session.manifest().project_id,
            asset,
            expected_project_revision: ProjectRevision::new(
                session.current_explorer_snapshot().unwrap().generation,
            ),
            max_bytes: cell_3d::render_recipe::MAX_RENDER_RECIPE_BYTES as u64,
        },
        OperationContext::default(),
    ))
    .unwrap()
}
fn semantic(v: serde_json::Value) -> SemanticValue {
    use serde_json::Value as V;
    match v {
        V::Null => SemanticValue::Null,
        V::Bool(v) => SemanticValue::Bool(v),
        V::String(v) => SemanticValue::Text(v),
        V::Number(v) => v
            .as_i64()
            .map(SemanticValue::Integer)
            .unwrap_or_else(|| SemanticValue::Number(v.as_f64().unwrap())),
        V::Array(v) => SemanticValue::List(v.into_iter().map(semantic).collect()),
        V::Object(v) => SemanticValue::Object(
            v.into_iter()
                .map(|(k, v)| {
                    (
                        format!("render_recipe.{k}")
                            .parse::<SemanticName>()
                            .unwrap(),
                        semantic(v),
                    )
                })
                .collect(),
        ),
    }
}
#[test]
fn render_recipe_formal_app_import_registration_prepare_and_saved_reopen() {
    let (dir, mut controller) = controller_fixture("RenderRecipeRegistration");
    let project = controller.current_project_id().unwrap();
    let unbound = RenderRecipeAsset::new();
    let history = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let initial = controller.handle(
        PROJECT_BROWSER_SOURCE_ID,
        ProjectExplorerAction::ImportFiles {
            destination_key: project.to_string(),
            files: vec![eui_components::ProjectExplorerImportFile {
                name: "Studio.cellrenderrecipe".into(),
                bytes: unbound.encode().unwrap(),
            }],
        },
    );
    let outcomes = drain_scene_tasks(&mut controller, initial);
    assert!(
        outcomes.iter().all(|o| o.error_code.is_none()),
        "{outcomes:?}"
    );
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap()
            .undo_len,
        history.undo_len + 1
    );
    let catalog = controller.current_catalog().unwrap();
    assert_eq!(catalog.assets.len(), 1);
    let asset = catalog.assets.values().next().unwrap();
    assert_eq!(asset.kind, render_recipe_asset_kind());
    assert_eq!(asset.path.as_str(), "Studio.cellrenderrecipe");
    let id = asset.id;
    let saved_revision = asset.current_revision;
    if let Some(revision) = saved_revision {
        assert_eq!(catalog.revisions[&revision].asset_id, id);
    }
    let imported = author(&controller, id);
    assert_eq!(imported.document.domain, RENDER_RECIPE_SCHEMA);
    assert_eq!(imported.saved_revision, saved_revision);
    assert!(!imported.document.dirty);
    assert_eq!(
        imported.document.bytes.as_ref(),
        unbound.encode().unwrap().as_slice()
    );
    assert_eq!(
        RenderRecipeAsset::decode(&imported.document.bytes).unwrap(),
        unbound
    );
    assert!(matches!(unbound.source, RecipeSource::None));
    assert!(unbound.require_bound_source().is_err());

    for (field, value, name) in [
        (
            "schema_id",
            serde_json::json!("cell.unknown_recipe"),
            "UnknownSchema.cellrenderrecipe",
        ),
        (
            "schema_version",
            serde_json::json!(2),
            "WrongVersion.cellrenderrecipe",
        ),
    ] {
        let before_catalog = controller.current_catalog().unwrap().clone();
        let before_history = controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap();
        let before_revision = controller
            .session
            .as_ref()
            .unwrap()
            .current_explorer_snapshot()
            .unwrap()
            .generation;
        let mut invalid = serde_json::to_value(&unbound).unwrap();
        invalid[field] = value;
        let initial = controller.handle(
            PROJECT_BROWSER_SOURCE_ID,
            ProjectExplorerAction::ImportFiles {
                destination_key: project.to_string(),
                files: vec![eui_components::ProjectExplorerImportFile {
                    name: name.into(),
                    bytes: serde_json::to_vec(&invalid).unwrap(),
                }],
            },
        );
        let rejected = drain_scene_tasks(&mut controller, initial);
        assert!(
            rejected.iter().any(|o| o.error_code.is_some()),
            "{rejected:?}"
        );
        assert_eq!(controller.current_catalog().unwrap(), before_catalog);
        assert_eq!(
            controller
                .session
                .as_ref()
                .unwrap()
                .history_state()
                .unwrap(),
            before_history
        );
        assert_eq!(
            controller
                .session
                .as_ref()
                .unwrap()
                .current_explorer_snapshot()
                .unwrap()
                .generation,
            before_revision
        );
        assert_eq!(author(&controller, id).document, imported.document);
    }

    // The same App-owned session exposes the registered domain to headless callers.
    // Constructing the candidate and preparing it perform no author write.
    let mut candidate = unbound.clone();
    candidate.settings.trace.environment_intensity = 3.5;
    candidate.settings.output.exposure_ev = 0.75;
    let before = author(&controller, id);
    let session = controller.session.clone().unwrap();
    let history = session.history_state().unwrap();
    let request = SemanticActionRequest {
        request_id: cell_id::SystemIdGenerator.generate(),
        target: render_recipe_root_ref(id),
        operation: "render_recipe.settings_set".parse().unwrap(),
        expected_revision: Some(before.document.revision),
        dry_run: false,
        arguments: BTreeMap::from([(
            "render_recipe.settings".parse().unwrap(),
            semantic(serde_json::to_value(&candidate.settings).unwrap()),
        )]),
    };
    #[cfg(feature = "memory-authoring-test")]
    let outcome = {
        // Sealed import may already have published its own bytes. Ordinary edits
        // still use the selected session-authoring contract before any explicit save.
        assert_eq!(
            controller.scene.authoring_mode,
            ProjectAuthoringMode::Session
        );
        let cursor = session.author_cursor().unwrap().unwrap();
        let plan = pollster::block_on(session.prepare_session_edit(
            cell_id::SystemIdGenerator.generate(),
            ProjectCommand::ApplySemanticAction { asset: id, request },
            "Confirm recipe settings".into(),
            before.project_revision,
            cursor,
        ))
        .unwrap();
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(author(&controller, id), before);
        let result = pollster::block_on(session.apply_prepared_session_edit(plan)).unwrap();
        assert_eq!(
            result.status,
            cell_project::ProjectSessionEditStatus::AcceptedInSession,
            "{result:?}"
        );
        assert_eq!(result.from, cursor);
        assert_eq!(result.to.seq, cursor.seq + 1);
        assert_eq!(result.published_revision, before.project_revision);
        controller.apply_session_history(
            (project, session.clone()),
            "Recipe settings confirmed".into(),
            Ok(result),
            None,
            None,
            Default::default(),
        )
    };
    #[cfg(not(feature = "memory-authoring-test"))]
    let outcome = {
        let plan = pollster::block_on(
            scene_editor::RenderRecipeProjectAdapter::prepare_render_recipe_action(
                session.as_ref(),
                project,
                id,
                before.project_revision,
                request,
                "Confirm recipe settings".into(),
                OperationContext::default(),
            ),
        )
        .unwrap()
        .unwrap();
        assert_eq!(session.history_state().unwrap(), history);
        assert_eq!(author(&controller, id), before);
        let result = pollster::block_on(session.apply_prepared(plan)).unwrap();
        assert_eq!(result.status, ProjectCommandStatus::Applied, "{result:?}");
        controller.apply_task_event(ProjectTaskEvent::CommandCompleted {
            result,
            label: "Recipe settings confirmed".into(),
            effects: CommandCompletionEffects::default(),
        })
    };
    assert_eq!(
        session.history_state().unwrap().undo_len,
        history.undo_len + 1
    );
    let changed = author(&controller, id);
    assert!(changed.document.dirty);
    assert_eq!(changed.document.revision, before.document.revision + 1);
    assert_eq!(
        RenderRecipeAsset::decode(&changed.document.bytes).unwrap(),
        candidate
    );
    drop(session);
    assert!(
        drain_scene_tasks(&mut controller, outcome)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    let initial = controller.save_project();
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    let saved = author(&controller, id);
    assert!(!saved.document.dirty);
    assert_eq!(
        RenderRecipeAsset::decode(&saved.document.bytes).unwrap(),
        candidate
    );
    assert_ne!(saved.saved_revision, saved_revision);
    assert!(controller.close_project().error_code.is_none());
    let initial = controller.open_project_path_with_access(
        &dir.path().join("RenderRecipeRegistration.cell"),
        "Reopen recipe",
        ProjectAccessMode::Writable,
    );
    assert!(
        drain_scene_tasks(&mut controller, initial)
            .iter()
            .all(|o| o.error_code.is_none())
    );
    let restored = author(&controller, id);
    assert_eq!(restored.document.domain, RENDER_RECIPE_SCHEMA);
    assert_eq!(restored.saved_revision, saved.saved_revision);
    assert!(!restored.document.dirty);
    assert_eq!(restored.document.bytes, saved.document.bytes);
    assert_eq!(
        RenderRecipeAsset::decode(&restored.document.bytes).unwrap(),
        candidate
    );
    assert_eq!(
        controller.current_catalog().unwrap().assets[&id].kind,
        render_recipe_asset_kind()
    );
}
