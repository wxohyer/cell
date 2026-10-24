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
fn legacy_blueprint_delta_and_byte_history_survive_explicit_capability_migration_and_recovery() {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(983_100_000);
        let project = ids.generate();
        let asset = ids.generate();
        let principal = PrincipalContext::new(ids.generate());
        let root = std::path::PathBuf::from(format!(
            "/Volumes/App/codex/cell-large-document-p1/fixtures/legacy-recovery-{}.cell",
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
        assert_eq!(session.flush_recovery().await.unwrap(), cursor.seq);
        drop(session);
        let proposal = plan_desktop_format_migration_with_domains(
            &root,
            ids.generate(),
            &ProjectMigrationDomainRegistry::new(vec![
                adapter.clone(),
                Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
                Arc::new(blueprint_editor::BlueprintLibraryProjectAdapter::new()),
            ])
            .unwrap(),
        )
        .await
        .unwrap();
        execute_desktop_format_migration_with_domains(
            &root,
            &proposal,
            &ProjectMigrationDomainRegistry::new(vec![
                adapter.clone(),
                Arc::new(blueprint_editor::BlueprintProjectAdapter::new()),
                Arc::new(blueprint_editor::BlueprintLibraryProjectAdapter::new()),
            ])
            .unwrap(),
        )
        .await
        .unwrap();
        let mut session = Session::open(
            storage(&root),
            ProjectAccessMode::Writable,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        session.register_domain_adapter(adapter.clone()).unwrap();
        let candidates = session.recovery_candidates().await.unwrap();
        let candidate = candidates
            .iter()
            .find(|c| c.base_matches_current_head && c.last_seq == cursor.seq)
            .expect("migration must rebase complete old recovery prefix");
        session
            .restore_recovery_segments(&principal, &candidate.paths)
            .await
            .unwrap();
        assert_eq!(session.edit_cursor(), cursor);
        assert_eq!(
            session.state().working_copies[&asset].bytes.as_ref(),
            &accepted
        );
        accept(&mut session, &principal, ProjectCommand::Undo).await;
        accept(&mut session, &principal, ProjectCommand::Undo).await;
        assert_eq!(
            session.state().working_copies[&asset].bytes.as_ref(),
            &original
        );
        accept(&mut session, &principal, ProjectCommand::Redo).await;
        accept(&mut session, &principal, ProjectCommand::Redo).await;
        assert_eq!(
            session.state().working_copies[&asset].bytes.as_ref(),
            &accepted
        );
        let identity = session.state().working_copies[&asset].bytes.root_identity();
        let cursor = session.edit_cursor();
        let history = session.history_state();
        let noop = action(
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
        accept(&mut session, &principal, noop).await;
        assert_eq!(
            session.state().working_copies[&asset].bytes.root_identity(),
            identity,
            "no-op/fallback prepare cannot silently replace authoritative root"
        );
        assert_eq!(session.edit_cursor(), cursor);
        assert_eq!(session.history_state(), history);
    });
}
