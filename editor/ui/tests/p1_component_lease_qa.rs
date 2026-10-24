//! Native Session component leases for both standalone Blueprint root implementations.
#![cfg(all(feature = "memory-first-authoring", not(target_arch = "wasm32")))]
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{Effect, PolicyRule, SubjectSelector};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use cell_storage::{DesktopFsStorage, StorageScheme};
use std::{collections::BTreeMap, sync::Arc};

fn storage(root: &std::path::Path) -> DesktopFsStorage {
    DesktopFsStorage::builder()
        .mount(StorageScheme::Project, root)
        .build()
        .unwrap()
}
#[test]
fn native_program_embedded_component_lease_survives_edit_and_retires_on_close() {
    fixture(false);
}
#[test]
fn native_library_working_component_lease_survives_edit_and_retires_on_close() {
    fixture(true);
}
fn fixture(library: bool) {
    pollster::block_on(async {
        let mut ids = SequenceIdGenerator::new(if library { 989_200_000 } else { 989_100_000 });
        let project = ids.generate();
        let asset = ids.generate();
        let node = ids.generate();
        let root = std::path::PathBuf::from(format!(
            "/Volumes/App/codex/cell-large-document-p1/fixtures/component-lease-{}-{}.cell",
            if library { "library" } else { "program" },
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        db::ProjectWorkspace::create(
            &root,
            db::ProjectManifest::new(project, "Component lease QA"),
        )
        .unwrap();
        let adapter: Arc<dyn ProjectDomainAdapter> = if library {
            Arc::new(blueprint_editor::BlueprintLibraryProjectAdapter::new())
        } else {
            Arc::new(blueprint_editor::BlueprintProjectAdapter::new())
        };
        let initial = adapter.create_document(asset).unwrap();
        let (bytes, definition, graph) = if library {
            let mut doc = blueprint_editor::library_document::decode_library(&initial).unwrap();
            doc.definition.graphs[0].data.push_node(
                blueprint_editor::NodeData::new(node, blueprint_editor::NodeTemplate::Float),
                [0., 0.],
            );
            (
                blueprint_editor::library_document::encode_library(&doc).unwrap(),
                doc.definition.id,
                doc.definition.graphs[0].id,
            )
        } else {
            let mut doc = blueprint_editor::decode_program(&initial).unwrap();
            let definition = doc.attachment.inline_definition_mut().unwrap();
            definition.graphs[0].data.push_node(
                blueprint_editor::NodeData::new(node, blueprint_editor::NodeTemplate::Float),
                [0., 0.],
            );
            let owner = definition.id;
            let graph = definition.graphs[0].id;
            (
                blueprint_editor::encode_program(&doc).unwrap(),
                owner,
                graph,
            )
        };
        adapter.validate_document(&bytes).unwrap();
        let mut catalog = db::ResourceCatalog::new(project, "Component lease QA");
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
                    SubjectSelector::Anyone,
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
                kind: if library {
                    blueprint_editor::library_document::library_asset_kind()
                } else {
                    db::AssetKind::Blueprint
                },
                path: db::AssetPath::new(if library {
                    "Blueprints/Lease.bpl"
                } else {
                    "Blueprints/Lease.bp"
                })
                .unwrap(),
                display_name: "Lease".into(),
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
                bytes: bytes.into(),
            },
        );
        let initial_session = ProjectResourceSession::create(
            storage(&root),
            state,
            ProjectAccessMode::Writable,
            ids.clone(),
            Default::default(),
        )
        .await
        .unwrap();
        drop(initial_session);
        let desktop = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        desktop.register_domain_adapter(adapter.clone()).unwrap();
        let target = blueprint_editor::GraphTarget::Definition { definition, graph };
        let accept_move = |x: f64, revision: u64| ProjectCommand::ApplySemanticAction {
            asset,
            request: SemanticActionRequest {
                request_id: cell_id::SystemIdGenerator.generate(),
                target: blueprint_editor::node_semantic_ref(asset.into_raw(), target, node),
                operation: "blueprint.node_move".parse().unwrap(),
                arguments: BTreeMap::from([
                    (
                        "blueprint.position_x".parse().unwrap(),
                        SemanticValue::Number(x),
                    ),
                    (
                        "blueprint.position_y".parse().unwrap(),
                        SemanticValue::Number(20.),
                    ),
                ]),
                expected_revision: Some(revision),
                dry_run: false,
            },
        };
        let result = desktop
            .accept_session_edit(
                ids.generate(),
                accept_move(64., 0),
                "Native component warmup".into(),
                desktop.revision(),
                desktop.edit_cursor().unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        let cursor = desktop.edit_cursor().unwrap();
        assert!(
            desktop
                .session_author_root_lease(project, asset, desktop.revision(), cursor, 1)
                .is_err(),
            "lease acquisition must honor retained byte budget"
        );
        let lease = desktop
            .session_author_root_lease(project, asset, desktop.revision(), cursor, 32 * 1024 * 1024)
            .unwrap();
        let schema = adapter.working_state_schema().unwrap().to_owned();
        assert_eq!(lease.working_schema(), Some(schema.as_str()));
        assert!(
            lease
                .read_component(&desktop, "qa.wrong.component.schema")
                .unwrap()
                .is_none()
        );
        let definition_view = blueprint_editor::working_definition_from_component(
            lease
                .read_component(&desktop, &schema)
                .unwrap()
                .expect("formal Native lease must expose its own root component"),
        )
        .unwrap();
        assert_eq!(definition_view.id(), definition);
        assert_eq!(
            definition_view
                .graph(target)
                .unwrap()
                .node_presentation(node)
                .unwrap()
                .position,
            [64., 20.]
        );
        let old_identity = lease.root_identity();
        let result = desktop
            .accept_session_edit(
                ids.generate(),
                accept_move(128., 1),
                "Native second component edit".into(),
                desktop.revision(),
                cursor,
            )
            .await
            .unwrap();
        assert_eq!(
            result.status,
            ProjectSessionEditStatus::AcceptedInSession,
            "{:?}",
            result.diagnostics
        );
        assert_eq!(lease.root_identity(), old_identity);
        let old_view = blueprint_editor::working_definition_from_component(
            lease.read_component(&desktop, &schema).unwrap().unwrap(),
        )
        .unwrap();
        assert_eq!(
            old_view
                .graph(target)
                .unwrap()
                .node_presentation(node)
                .unwrap()
                .position,
            [64., 20.]
        );
        let current = desktop
            .session_author_root_lease(
                project,
                asset,
                desktop.revision(),
                desktop.edit_cursor().unwrap(),
                32 * 1024 * 1024,
            )
            .unwrap();
        assert_ne!(current.root_identity(), old_identity);
        let current_view = blueprint_editor::working_definition_from_component(
            current.read_component(&desktop, &schema).unwrap().unwrap(),
        )
        .unwrap();
        assert_eq!(
            current_view
                .graph(target)
                .unwrap()
                .node_presentation(node)
                .unwrap()
                .position,
            [128., 20.]
        );
        drop(desktop);
        let reopened = DesktopProjectSession::open(&root, ProjectAccessMode::Writable)
            .await
            .unwrap();
        reopened.register_domain_adapter(adapter).unwrap();
        assert!(
            lease.read_component(&reopened, &schema).is_err(),
            "closed Session lease must not authorize against a new lifecycle"
        );
    });
}
