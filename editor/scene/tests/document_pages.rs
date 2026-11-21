#![cfg(not(target_arch = "wasm32"))]

use blueprint_editor::{
    BlueprintProjectAdapter, GraphTarget, graph_semantic_ref, node_semantic_ref,
};
use cell_3d::{
    asset::{
        AssetData, AssetDocument, CoordinateSystem, LocalId, ModelAsset, ModelNode, Transform,
    },
    document::{SceneComponentKind, SceneDocument},
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectCommand, ProjectCommandError,
    ProjectCommandStatus, ProjectCreateRequest, ProjectDocumentInitialState, ProjectDomainAdapter,
    ProjectDomainPreparationBudget, ProjectDomainQuery, ProjectLifecycleCommands, ProjectLocator,
    ProjectStoreProvider,
};
use cell_semantics::{SemanticActionRequest, SemanticValue};
use db::{AssetId, AssetImport, AssetKind, AssetPath};
use scene_editor::{SceneProjectAdapter, ThreeDResourceAdapter, entity_ref};
use std::{
    io::{Seek, SeekFrom, Write},
    path::Path,
    sync::Arc,
};

const UNOPENED_MARKER: &str = "unopened scene payload sentinel";
const MODEL_MARKER: &str = "shared model payload sentinel";

struct FixtureBudget;
impl ProjectDomainPreparationBudget for FixtureBudget {
    fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
        Ok(())
    }
}

fn imported(id: AssetId, kind: AssetKind, path: &str, bytes: Vec<u8>) -> AssetImport {
    AssetImport {
        id,
        kind,
        path: AssetPath::new(path).unwrap(),
        display_name: path.into(),
        tags: Default::default(),
        message: "paged domain fixture".into(),
        bytes,
    }
}

// Damage bytes inside an unopened range in the disposable fixture. Directory
// and dependency metadata occupy separate verified records in the same segment.
fn damage_payload(project: &Path, marker: &str) {
    let segments = project.join(".cell/document-storage/segments");
    let mut found = None;
    for entry in std::fs::read_dir(segments).unwrap() {
        let path = entry.unwrap().path();
        let bytes = std::fs::read(&path).unwrap();
        for offset in bytes
            .windows(marker.len())
            .enumerate()
            .filter_map(|(i, bytes)| (bytes == marker.as_bytes()).then_some(i))
        {
            assert!(found.replace((path.clone(), offset)).is_none());
        }
    }
    let (path, offset) = found.expect("unique fixture payload marker");
    let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(offset as u64)).unwrap();
    file.write_all(b"!").unwrap();
}

#[test]
fn document_pages_scene_and_blueprint_keep_unopened_bodies_out_of_author_commands() {
    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("DomainPages.cell");
        let locator = ProjectLocator::DesktopPath(path.clone());
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));

        let blueprint = Arc::new(BlueprintProjectAdapter::new());
        blueprint.prepare_environment(&mut FixtureBudget).unwrap();
        let scene = Arc::new(SceneProjectAdapter::new());
        provider
            .register_domain_adapters(vec![
                blueprint.clone(),
                scene.clone(),
                Arc::new(ThreeDResourceAdapter::new()),
            ])
            .unwrap();

        let mut ids = SequenceIdGenerator::new(4100);
        let blueprint_asset = ids.generate();
        let first_scene = ids.generate();
        let second_scene = ids.generate();
        let unopened = ids.generate();
        let model = ids.generate();
        let make_scene = |ids: &mut SequenceIdGenerator| {
            let mut doc = SceneDocument::new("Editable Scene");
            let entity = doc.create_entity(ids, None, "Before rename").unwrap();
            doc.add_component(
                ids,
                entity,
                SceneComponentKind::MeshRenderer {
                    model,
                    material_bindings: Vec::new(),
                    cast_shadows: true,
                    receive_shadows: true,
                },
            )
            .unwrap();
            (scene.encode(&doc).unwrap(), entity)
        };
        let (first_body, entity) = make_scene(&mut ids);
        let (second_body, _) = make_scene(&mut ids);
        let model_body = AssetDocument::new(AssetData::Model(ModelAsset {
            lighting: None,
            skinning: None,
            coordinates: CoordinateSystem::RightHandedYUpMeters,
            blocks: Vec::new(),
            nodes: vec![ModelNode {
                id: LocalId::new("node:root").unwrap(),
                name: MODEL_MARKER.into(),
                parent: None,
                transform: Transform::default(),
                mesh: None,
            }],
            meshes: Vec::new(),
            material_slots: Vec::new(),
        }))
        .encode()
        .unwrap();
        let program = blueprint.create_document(blueprint_asset).unwrap();
        let graph = blueprint.decode_graph(&program, None).unwrap().0;
        let GraphTarget::Definition {
            graph: graph_id, ..
        } = graph;
        let assets = vec![
            imported(first_scene, AssetKind::Scene, "First.scene", first_body),
            imported(
                second_scene,
                AssetKind::Scene,
                "Second.scene",
                second_body.clone(),
            ),
            imported(
                unopened,
                AssetKind::Scene,
                "Unopened.scene",
                scene.encode(&SceneDocument::new(UNOPENED_MARKER)).unwrap(),
            ),
            imported(model, AssetKind::Model, "Shared.model", model_body),
            imported(
                blueprint_asset,
                AssetKind::Blueprint,
                "Editable.blueprint",
                program,
            ),
        ];
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_document_project(
                ProjectCreateRequest {
                    name: "Domain Pages".into(),
                    locator: Some(locator.clone()),
                },
                ProjectDocumentInitialState {
                    main: Some(first_scene),
                    assets,
                },
            )
            .await
            .unwrap();

        damage_payload(&path, UNOPENED_MARKER);
        damage_payload(&path, MODEL_MARKER);
        let first = session.open_document(first_scene).await.unwrap();
        let second = session.open_document(second_scene).await.unwrap();
        assert_eq!(
            first.working.referenced_assets(),
            second.working.referenced_assets()
        );
        assert_eq!(first.working.referenced_assets()[0].asset, model);
        assert!(session.current_open_document(unopened).is_err());

        let mut rename_query = ProjectDomainQuery::new(first_scene);
        rename_query.query.scope = Some(entity_ref(first_scene, entity));
        let scene_receipt = session
            .execute_document_command(
                first.baseline,
                ProjectCommand::ApplySemanticAction {
                    asset: first_scene,
                    request: SemanticActionRequest {
                        request_id: ids.generate(),
                        operation: "scene.entity_rename".parse().unwrap(),
                        target: entity_ref(first_scene, entity),
                        arguments: [(
                            "scene.name".parse().unwrap(),
                            SemanticValue::Text("Accepted name".into()),
                        )]
                        .into_iter()
                        .collect(),
                        expected_revision: Some(first.baseline.document_revision()),
                        dry_run: false,
                    },
                },
            )
            .await
            .unwrap();
        assert_eq!(
            scene_receipt.result.status,
            ProjectCommandStatus::AcceptedInSession
        );
        let view = session
            .query_document(scene_receipt.baseline, rename_query)
            .await
            .unwrap();
        assert_eq!(view.snapshot.nodes[0].label, "Accepted name");
        assert_eq!(
            session
                .current_open_document(second_scene)
                .unwrap()
                .working
                .encode(),
            second_body
        );
        assert_eq!(
            session
                .open_saved_document(first_scene)
                .await
                .unwrap()
                .working
                .encode(),
            first.working.encode()
        );
        session.flush_document_recovery().await.unwrap();
        let transform = [
            ("scene.translation_x", -0.0),
            ("scene.translation_y", 6.0),
            ("scene.translation_z", 0.0),
            ("scene.rotation_x", 0.0),
            ("scene.rotation_y", 0.0),
            ("scene.rotation_z", 0.0),
            ("scene.rotation_w", 1.0),
            ("scene.scale_x", 1.0),
            ("scene.scale_y", 1.0),
            ("scene.scale_z", 1.0),
        ];
        session
            .execute_document_command(
                scene_receipt.baseline,
                ProjectCommand::ApplySemanticAction {
                    asset: first_scene,
                    request: SemanticActionRequest {
                        request_id: ids.generate(),
                        target: entity_ref(first_scene, entity),
                        operation: "scene.transform_set".parse().unwrap(),
                        arguments: transform
                            .into_iter()
                            .map(|(key, value)| {
                                (key.parse().unwrap(), SemanticValue::Number(value))
                            })
                            .collect(),
                        expected_revision: Some(scene_receipt.baseline.document_revision()),
                        dry_run: false,
                    },
                },
            )
            .await
            .unwrap();
        let scene_root = session.current_open_document(first_scene).unwrap().working;
        assert_eq!(
            scene_root.encoded_size_upper_bound(),
            scene_root.encode().len()
        );
        session.flush_document_recovery().await.unwrap();

        let doc = session.open_document(blueprint_asset).await.unwrap();
        let registry = blueprint_editor::BlueprintNodeRegistry::new();
        let float_kind = registry
            .definition(blueprint_editor::NodeTemplate::Float)
            .kind
            .to_string();
        let add = session
            .execute_document_command(
                doc.baseline,
                ProjectCommand::ApplySemanticAction {
                    asset: blueprint_asset,
                    request: SemanticActionRequest {
                        request_id: ids.generate(),
                        operation: "blueprint.node_create".parse().unwrap(),
                        target: graph_semantic_ref(blueprint_asset.into_raw(), graph),
                        arguments: [(
                            "blueprint.node_kind".parse().unwrap(),
                            SemanticValue::Text(float_kind),
                        )]
                        .into_iter()
                        .collect(),
                        expected_revision: Some(doc.baseline.document_revision()),
                        dry_run: false,
                    },
                },
            )
            .await
            .unwrap();
        session.flush_document_recovery().await.unwrap();
        let accepted = session.current_open_document(blueprint_asset).unwrap();
        let working =
            blueprint_editor::working_definition_from_state(accepted.working.as_ref()).unwrap();
        let node = working.graph(graph).unwrap().nodes().last().unwrap().id;
        let title = "Paged Blueprint title";
        let target = node_semantic_ref(blueprint_asset.into_raw(), graph, node);
        let update = session
            .execute_document_command(
                add.baseline,
                ProjectCommand::ApplySemanticAction {
                    asset: blueprint_asset,
                    request: SemanticActionRequest {
                        request_id: ids.generate(),
                        operation: "blueprint.property_set".parse().unwrap(),
                        target: target.clone(),
                        arguments: [
                            (
                                "blueprint.property_name".parse().unwrap(),
                                SemanticValue::Text("blueprint.title".into()),
                            ),
                            (
                                "blueprint.property_value".parse().unwrap(),
                                SemanticValue::Text(title.into()),
                            ),
                        ]
                        .into_iter()
                        .collect(),
                        expected_revision: Some(add.baseline.document_revision()),
                        dry_run: false,
                    },
                },
            )
            .await
            .unwrap();
        let mut query = ProjectDomainQuery::new(blueprint_asset);
        query.query.scope = Some(target);
        let view = session
            .query_document(update.baseline, query.clone())
            .await
            .unwrap();
        assert_eq!(view.snapshot.nodes[0].label, title);
        session.flush_document_recovery().await.unwrap();
        session
            .save_document_project(update.baseline, ids.generate())
            .await
            .unwrap();
        drop(session);

        let reopened = provider
            .open_document_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        let final_blueprint = reopened.open_document(blueprint_asset).await.unwrap();
        let view = reopened
            .query_document(final_blueprint.baseline, query)
            .await
            .unwrap();
        assert_eq!(view.snapshot.nodes[0].label, title);
        let saved = blueprint
            .decode_program(&final_blueprint.working.encode())
            .unwrap();
        assert_eq!(saved.main_graph, graph_id);
        assert_eq!(
            saved
                .attachment
                .inline_definition()
                .unwrap()
                .graph(graph_id)
                .unwrap()
                .nodes
                .last()
                .unwrap()
                .id,
            node
        );
        let saved_scene = reopened.open_document(first_scene).await.unwrap();
        let saved_scene_document = scene.decode(&saved_scene.working.encode()).unwrap();
        assert_eq!(saved_scene_document.entities[&entity].name, "Accepted name");
        let translation = saved_scene_document.transform(entity).unwrap().translation;
        assert_eq!(translation[0].to_bits(), (-0.0_f64).to_bits());
        assert_eq!(translation[1], 6.0);
        assert_eq!(saved_scene.working.referenced_assets()[0].asset, model);
        assert!(reopened.open_document(unopened).await.is_err());
    });
}
