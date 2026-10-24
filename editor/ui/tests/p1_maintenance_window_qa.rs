//! Independent cross-layer migration/recovery fixture using the real UI adapter.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, PrincipalContext, SubjectSelector};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use cell_storage::{DesktopFsStorage, StorageScheme};
use std::{collections::BTreeMap, sync::Arc};
use ui_editor::{UiProjectAdapter, widget_ref};
type Session = ProjectResourceSession<DesktopFsStorage, SequenceIdGenerator>;
fn storage(root: &std::path::Path) -> DesktopFsStorage {
    DesktopFsStorage::builder()
        .mount(StorageScheme::Project, root)
        .build()
        .unwrap()
}
fn submit_request(
    session: &Session,
    principal: &PrincipalContext,
    command: ProjectCommand,
) -> ProjectSessionEditRequest {
    ProjectSessionEditRequest {
        expected: session.edit_cursor(),
        command: ProjectCommandRequest {
            command_id: cell_id::SystemIdGenerator.generate(),
            expected_revision: session.revision(),
            principal: principal.clone(),
            label: "Independent P1 session".into(),
            merge_key: None,
            dry_run: false,
            command,
        },
    }
}
async fn accept(session: &mut Session, principal: &PrincipalContext, command: ProjectCommand) {
    let request = submit_request(session, principal, command);
    let result = session.accept_in_session(&request).await;
    assert_eq!(
        result.status,
        ProjectSessionEditStatus::AcceptedInSession,
        "{:?}",
        result.diagnostics
    );
}
fn action(
    session: &Session,
    asset: db::AssetId,
    target: cell_semantics::SemanticRef,
    operation: &str,
    args: BTreeMap<cell_semantics::SemanticName, SemanticValue>,
) -> ProjectCommand {
    ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: cell_id::SystemIdGenerator.generate(),
            target,
            operation: operation.parse().unwrap(),
            arguments: args,
            expected_revision: Some(session.state().working_copies[&asset].revision),
            dry_run: false,
        },
    }
}
#[test]
fn recovery_maintenance_windows_report_cached_materialization_separately_from_author_edits() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(983_100_000);
        let project = ids.generate();
        let asset = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let root = std::path::PathBuf::from(format!(
            "/Volumes/App/codex/cell-large-document-p1/fixtures/maintenance-window-{}.cell",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        db::ProjectWorkspace::create(
            &root,
            db::ProjectManifest::new(project, "Legacy recovery QA"),
        )
        .unwrap();
        let adapter = Arc::new(UiProjectAdapter::new());
        let mut doc = adapter
            .decode_layout(&adapter.create_layout_document(asset).unwrap())
            .unwrap();
        let mut behavior =
            blueprint_editor::behavior::deterministic_initial_behavior(*asset.as_raw());
        let node = ids.generate();
        behavior.definition.graphs[0].data.push_node(
            blueprint_editor::NodeData::new(node, blueprint_editor::NodeTemplate::Float),
            [0., 0.],
        );
        let graph = blueprint_editor::GraphTarget::Definition {
            definition: behavior.definition.id,
            graph: behavior.definition.graphs[0].id,
        };
        doc.attachment = Some(blueprint_definition::BehaviorAttachment::from_inline(
            ids.generate(),
            behavior,
        ));
        let original = adapter.encode_layout(&doc).unwrap();
        let mut catalog = db::ResourceCatalog::new(project, "Legacy recovery QA");
        let scope = db::project_scope(&catalog).unwrap();
        for capability in [
            "project.view",
            "asset.view",
            "project.domain.edit",
            "project.domain.commit",
        ] {
            catalog
                .policies
                .insert(PolicyRule::new(
                    ids.generate(),
                    SubjectSelector::Principal(principal.principal()),
                    capability.parse().unwrap(),
                    scope.clone(),
                    Effect::Allow,
                ))
                .unwrap();
        }
        let now = chrono::Utc::now();
        catalog.assets.insert(
            asset,
            db::AssetRecord {
                id: asset,
                kind: db::AssetKind::Custom("ui".into()),
                path: db::AssetPath::new("UI/Main.eui").unwrap(),
                display_name: "Main".into(),
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            },
        );
        let mut state = ProjectResourceState::new(catalog, Default::default()).unwrap();
        state.working_copies.insert(
            asset,
            ProjectWorkingCopy {
                domain: adapter.domain().to_string(),
                revision: 0,
                dirty: true,
                bytes: original.clone().into(),
            },
        );
        let mut session = Session::create(
            storage(&root),
            state,
            ProjectAccessMode::Writable,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        session.register_domain_adapter(adapter.clone()).unwrap();
        let moved = action(
            &session,
            asset,
            blueprint_editor::node_semantic_ref(asset.into_raw(), graph, node),
            "blueprint.node_move",
            BTreeMap::from([
                (
                    "blueprint.position_x".parse().unwrap(),
                    SemanticValue::Number(64.),
                ),
                (
                    "blueprint.position_y".parse().unwrap(),
                    SemanticValue::Number(20.),
                ),
            ]),
        );
        accept(&mut session, &principal, moved).await;
        // Inline owning-root metadata is the registered complete byte fallback.
        let renamed = action(
            &session,
            asset,
            widget_ref(asset, doc.root),
            "ui.property_set",
            BTreeMap::from([
                (
                    "ui.property_name".parse().unwrap(),
                    SemanticValue::Text("name".into()),
                ),
                (
                    "ui.property_value".parse().unwrap(),
                    SemanticValue::Text("legacy_root".into()),
                ),
            ]),
        );
        accept(&mut session, &principal, renamed).await;
        let accepted = session.state().working_copies[&asset]
            .bytes
            .as_ref()
            .clone();
        let cursor = session.edit_cursor();

        let a = measure_flush(&mut session, "A_mixed_old_byte_fallback").await;
        assert_eq!(a, cursor.seq);
        assert!(
            session
                .recovery_candidates()
                .await
                .unwrap()
                .iter()
                .any(|candidate| candidate.base_matches_current_head
                    && candidate.last_seq == cursor.seq)
        );
        let history_after_a = session.history_state();
        let author_capture = cell_project::diagnostics::ProjectPerformanceCapture::start(32768);
        let definition = blueprint_definition::DefinitionWorkCapture::start();
        let blueprint = blueprint_editor::BlueprintCodecWorkCapture::start();
        let ui = ui_editor::owning_working::UiAuthorWorkCapture::start();
        let moved_again = action(
            &session,
            asset,
            blueprint_editor::node_semantic_ref(asset.into_raw(), graph, node),
            "blueprint.node_move",
            BTreeMap::from([
                (
                    "blueprint.position_x".parse().unwrap(),
                    SemanticValue::Number(128.),
                ),
                (
                    "blueprint.position_y".parse().unwrap(),
                    SemanticValue::Number(40.),
                ),
            ]),
        );
        accept(&mut session, &principal, moved_again).await;
        author_capture.stop();
        definition.stop();
        blueprint.stop();
        ui.stop();
        println!(
            "P1_MAINTENANCE_AUTHOR_WINDOW {}",
            serde_json::json!({"core": author_capture.snapshot(), "definition": definition.snapshot(), "blueprint": blueprint.snapshot(), "ui": ui.snapshot()})
        );
        let final_cursor = session.edit_cursor();
        let b = measure_flush(&mut session, "B_subsequent_typed_only").await;
        let final_bytes = session.state().working_copies[&asset]
            .bytes
            .as_ref()
            .clone();
        assert_eq!(b, final_cursor.seq);
        assert_eq!(session.edit_cursor(), final_cursor);
        assert!(
            session
                .recovery_candidates()
                .await
                .unwrap()
                .iter()
                .any(|candidate| candidate.base_matches_current_head
                    && candidate.last_seq == final_cursor.seq)
        );
        drop(session);
        let mut restored = Session::open(
            storage(&root),
            ProjectAccessMode::Writable,
            ids,
            Default::default(),
        )
        .await
        .unwrap();
        restored.register_domain_adapter(adapter).unwrap();
        let candidates = restored.recovery_candidates().await.unwrap();
        let candidate = candidates
            .iter()
            .find(|candidate| {
                candidate.base_matches_current_head && candidate.last_seq == final_cursor.seq
            })
            .unwrap();
        restored
            .restore_recovery_segments(&principal, &candidate.paths)
            .await
            .unwrap();
        assert_eq!(restored.edit_cursor(), final_cursor);
        assert_eq!(
            restored.state().working_copies[&asset].bytes.as_ref(),
            &final_bytes
        );
        accept(&mut restored, &principal, ProjectCommand::Undo).await;
        assert_eq!(
            restored.state().working_copies[&asset].bytes.as_ref(),
            &accepted
        );
        assert_eq!(restored.history_state().undo_len, history_after_a.undo_len);
        assert_eq!(restored.history_state().redo_len, 1);
        println!("P1_MAINTENANCE_WINDOW_COMPLETE root={}", root.display());
    });
}
async fn measure_flush(session: &mut Session, name: &str) -> u64 {
    use cell_project::diagnostics::{ProjectPerformanceCapture, ProjectPerformanceStage};
    let cursor = session.edit_cursor();
    let before = session.state().clone();
    let core = ProjectPerformanceCapture::start(32768);
    let definition = blueprint_definition::DefinitionWorkCapture::start();
    let blueprint = blueprint_editor::BlueprintCodecWorkCapture::start();
    let ui = ui_editor::owning_working::UiAuthorWorkCapture::start();
    let persisted = session.flush_recovery().await.unwrap();
    core.stop();
    definition.stop();
    blueprint.stop();
    ui.stop();
    let core = core.snapshot();
    let definition = definition.snapshot();
    let blueprint = blueprint.snapshot();
    let ui = ui.snapshot();
    let requested = core
        .totals
        .iter()
        .find(|total| total.stage == ProjectPerformanceStage::DocumentMaterializeRequest)
        .map_or(0, |total| total.records);
    let materialized = core
        .totals
        .iter()
        .find(|total| total.stage == ProjectPerformanceStage::DocumentMaterialize)
        .map_or(0, |total| total.records);
    let actual_codec = ui.work.full_decodes
        + ui.work.full_encodes
        + blueprint.document_decodes
        + blueprint.document_encodes;
    let classification = if requested > 0 && actual_codec == 0 && materialized == 0 {
        "cached_materialization_requested_without_full_codec"
    } else if requested == 0 && actual_codec == 0 && materialized == 0 {
        "no_materialization_requested_or_full_codec"
    } else {
        "observed_work_requires_individual_record_analysis"
    };
    let evidence = serde_json::json!({"window": name, "classification": classification, "cursor": cursor, "persisted": persisted, "requested": requested, "materialized": materialized, "actual_codec": actual_codec, "core": core, "definition": definition, "blueprint": blueprint, "ui": ui});
    println!("P1_MAINTENANCE_WINDOW {evidence}");
    let output =
        std::path::Path::new("/Volumes/App/codex/cell-large-document-p1/maintenance-windows");
    std::fs::create_dir_all(output).unwrap();
    std::fs::write(
        output.join(format!(
            "{name}-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )),
        serde_json::to_vec_pretty(&evidence).unwrap(),
    )
    .unwrap();
    assert_eq!(
        session.edit_cursor(),
        cursor,
        "maintenance may not advance author authority"
    );
    assert_eq!(
        session.state(),
        &before,
        "maintenance may not alter accepted work"
    );
    assert_eq!(persisted, cursor.seq);
    assert_eq!(
        evidence["core"]["dropped"], 0,
        "full record evidence must fit capture capacity"
    );
    persisted
}
