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
    fn read_frame(
        project: &Path,
        seg_hex: &str,
        offset: u64,
        length: u32,
    ) -> (std::path::PathBuf, Vec<u8>) {
        let path = project.join(format!(".cell/document-storage/segments/{seg_hex}.dat"));
        let file_bytes = std::fs::read(&path).unwrap();
        let framed = &file_bytes[offset as usize..(offset + u64::from(length)) as usize];
        let logical = match framed[0] {
            0 => framed[1..].to_vec(),
            1 => {
                let len = u32::from_le_bytes(framed[1..5].try_into().unwrap()) as usize;
                let mut out = Vec::with_capacity(len);
                let mut dec = flate2::Decompress::new(false);
                dec.decompress_vec(&framed[5..], &mut out, flate2::FlushDecompress::Finish)
                    .unwrap();
                out
            }
            tag => panic!("unexpected frame tag {tag}"),
        };
        (path, logical)
    }
    fn parse_ref(page: &[u8], at: usize) -> (String, u64, u32) {
        let mut seg = String::with_capacity(64);
        for b in &page[at..at + 32] {
            use std::fmt::Write as _;
            let _ = write!(seg, "{b:02x}");
        }
        let offset = u64::from_le_bytes(page[at + 32..at + 40].try_into().unwrap());
        let length = u32::from_le_bytes(page[at + 40..at + 44].try_into().unwrap());
        (seg, offset, length)
    }
    let head: serde_json::Value =
        serde_json::from_slice(&std::fs::read(project.join(".cell/HEAD.json")).unwrap()).unwrap();
    let dir = &head["author_directory"];
    let (_, dir_bytes) = read_frame(
        project,
        dir["segment"]
            .as_str()
            .unwrap()
            .strip_prefix("blob:")
            .unwrap(),
        dir["offset"].as_u64().unwrap(),
        dir["length"].as_u64().unwrap() as u32,
    );
    assert_eq!(dir_bytes[22], 0, "fixture directory fits in one leaf");
    let count = u16::from_le_bytes(dir_bytes[23..25].try_into().unwrap()) as usize;
    let mut found = None;
    for i in 0..count {
        let row_pos = 25 + i * 192;
        let (r_seg, r_off, r_len) = parse_ref(&dir_bytes, row_pos + 116);
        let (_, root_bytes) = read_frame(project, &r_seg, r_off, r_len);
        let (idx_seg, idx_off, idx_len) = parse_ref(&root_bytes, 46);
        let (_, idx_bytes) = read_frame(project, &idx_seg, idx_off, idx_len);
        let group_count = u16::from_le_bytes(idx_bytes[38..40].try_into().unwrap()) as usize;
        let mut pos = 40;
        for _ in 0..group_count {
            let chunk_count =
                u16::from_le_bytes(idx_bytes[pos + 33..pos + 35].try_into().unwrap()) as usize;
            pos += 35;
            for _ in 0..chunk_count {
                let (c_seg, c_off, c_len) = parse_ref(&idx_bytes, pos);
                pos += 76;
                let (seg_path, chunk_logical) = read_frame(project, &c_seg, c_off, c_len);
                if chunk_logical
                    .windows(marker.len())
                    .any(|w| w == marker.as_bytes())
                {
                    assert!(
                        found
                            .replace((seg_path, c_off + u64::from(c_len) - 1))
                            .is_none()
                    );
                }
            }
        }
    }
    let (path, corrupt_at) = found.expect("unique fixture payload marker");
    let mut file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    use std::io::Read as _;
    file.seek(SeekFrom::Start(corrupt_at)).unwrap();
    let mut b = [0u8; 1];
    file.read_exact(&mut b).unwrap();
    b[0] ^= 0xff;
    file.seek(SeekFrom::Start(corrupt_at)).unwrap();
    file.write_all(&b).unwrap();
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
            thumbnail_view: Default::default(),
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
        assert!(
            scene_root.encoded_size_upper_bound() >= scene_root.encode().len()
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

#[test]
fn document_pages_edit_empty_scene_and_blueprint_through_save_and_reopen() {
    use blueprint_editor::{BlueprintNodeRegistry, NodeTemplate, pin_semantic_ref};
    use cell_project::{
        ProjectChange, ProjectDocumentProjectHandle, ProjectDocumentSource, ProjectEntryRef,
    };
    use cell_semantics::SemanticRef;
    use scene_editor::scene_root_ref;

    async fn edit<'a>(
        session: &ProjectDocumentProjectHandle,
        asset: AssetId,
        ids: &mut SequenceIdGenerator,
        operation: &str,
        target: SemanticRef,
        arguments: impl IntoIterator<Item = (&'a str, SemanticValue)>,
    ) {
        let baseline = session.current_open_document(asset).unwrap().baseline;
        let result = session
            .execute_document_command(
                baseline,
                ProjectCommand::ApplySemanticAction {
                    asset,
                    request: SemanticActionRequest {
                        request_id: ids.generate(),
                        operation: operation.parse().unwrap(),
                        target,
                        arguments: arguments
                            .into_iter()
                            .map(|(name, value)| (name.parse().unwrap(), value))
                            .collect(),
                        expected_revision: Some(baseline.document_revision()),
                        dry_run: false,
                    },
                },
            )
            .await
            .unwrap_or_else(|error| panic!("{operation}: {error}"));
        assert_eq!(
            result.result.status,
            ProjectCommandStatus::AcceptedInSession,
            "{operation}: {:?}",
            result.result.diagnostics
        );
        assert!(result.result.diff.changes.iter().any(
            |change| matches!(change, ProjectChange::Semantic { diff, .. } if !diff.changes.is_empty())
        ));
        session.flush_document_recovery().await.unwrap();
    }

    async fn history(
        session: &ProjectDocumentProjectHandle,
        asset: AssetId,
        command: ProjectCommand,
    ) {
        let baseline = session.current_open_document(asset).unwrap().baseline;
        let result = session
            .execute_document_command(baseline, command)
            .await
            .unwrap();
        assert_eq!(
            result.result.status,
            ProjectCommandStatus::AcceptedInSession
        );
        session.flush_document_recovery().await.unwrap();
    }

    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let locator = ProjectLocator::DesktopPath(temp.path().join("EmptyDomainPages.cell"));
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        let blueprint = Arc::new(BlueprintProjectAdapter::new());
        blueprint.prepare_environment(&mut FixtureBudget).unwrap();
        let scene = Arc::new(SceneProjectAdapter::new());
        provider
            .register_domain_adapters(vec![scene.clone(), blueprint.clone()])
            .unwrap();
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_empty_document_project(ProjectCreateRequest {
                name: "Empty domain documents".into(),
                locator: Some(locator.clone()),
            })
            .await
            .unwrap();
        let mut ids = SequenceIdGenerator::new(9100);
        let project = session.manifest().project_id;
        for (name, kind) in [
            ("World.scene", AssetKind::Scene),
            ("Program.blueprint", AssetKind::Blueprint),
        ] {
            let result = session
                .execute_project_command(
                    session.current_revision().unwrap(),
                    ids.generate(),
                    ProjectCommand::CreateAsset {
                        parent: ProjectEntryRef::Project { id: project },
                        name: name.into(),
                        kind,
                    },
                )
                .await
                .unwrap();
            assert_eq!(result.status, ProjectCommandStatus::AcceptedInSession);
            session.flush_document_recovery().await.unwrap();
        }
        let assets = session
            .list_project_documents(ProjectDocumentSource::Author, None, 8)
            .await
            .unwrap()
            .assets;
        let scene_asset = assets
            .iter()
            .find(|row| row.kind == AssetKind::Scene)
            .unwrap()
            .id;
        let program_asset = assets
            .iter()
            .find(|row| row.kind == AssetKind::Blueprint)
            .unwrap()
            .id;
        let open_scene = session.open_document(scene_asset).await.unwrap();
        assert!(
            scene
                .decode(&open_scene.working.encode())
                .unwrap()
                .entities
                .is_empty()
        );
        let current_scene = || {
            scene
                .decode(
                    &session
                        .current_open_document(scene_asset)
                        .unwrap()
                        .working
                        .encode(),
                )
                .unwrap()
        };

        edit(
            &session,
            scene_asset,
            &mut ids,
            "scene.entity_create",
            scene_root_ref(scene_asset),
            [("scene.name", SemanticValue::Text("First object".into()))],
        )
        .await;
        let entity = current_scene().roots[0];
        let target = entity_ref(scene_asset, entity);
        edit(
            &session,
            scene_asset,
            &mut ids,
            "scene.component_add",
            target.clone(),
            [("scene.component_kind", SemanticValue::Text("camera".into()))],
        )
        .await;
        let transform = [
            ("scene.translation_x", 3.0),
            ("scene.translation_y", 0.0),
            ("scene.translation_z", 0.0),
            ("scene.rotation_x", 0.0),
            ("scene.rotation_y", 0.0),
            ("scene.rotation_z", 0.0),
            ("scene.rotation_w", 1.0),
            ("scene.scale_x", 1.0),
            ("scene.scale_y", 1.0),
            ("scene.scale_z", 1.0),
        ];
        edit(
            &session,
            scene_asset,
            &mut ids,
            "scene.transform_set",
            target.clone(),
            transform
                .into_iter()
                .map(|(key, value)| (key, SemanticValue::Number(value))),
        )
        .await;
        let surface = cell_3d::ui_surface::UiSurface::default();
        edit(
            &session,
            scene_asset,
            &mut ids,
            "scene.ui_surface_add",
            target.clone(),
            [(
                "scene.ui_surface",
                SemanticValue::Text(serde_json::to_string(&surface).unwrap()),
            )],
        )
        .await;
        let component = current_scene()
            .components
            .values()
            .find(|row| matches!(row.kind, SceneComponentKind::UiSurface(_)))
            .unwrap()
            .id;
        let edited = cell_3d::ui_surface::UiSurface {
            world_width: 2.5,
            ..surface
        };
        edit(
            &session,
            scene_asset,
            &mut ids,
            "scene.ui_surface_set",
            scene_editor::component_ref(scene_asset, entity, component),
            [(
                "scene.ui_surface",
                SemanticValue::Text(serde_json::to_string(&edited).unwrap()),
            )],
        )
        .await;
        let authored_scene = current_scene();
        assert_eq!(
            authored_scene.components[&component].kind,
            SceneComponentKind::UiSurface(edited)
        );
        assert!(authored_scene.components.values().any(|row| matches!(
            &row.kind, SceneComponentKind::Transform(value) if value.translation[0] == 3.0
        )));
        assert!(
            authored_scene
                .components
                .values()
                .any(|row| matches!(row.kind, SceneComponentKind::Camera { .. }))
        );
        edit(
            &session,
            scene_asset,
            &mut ids,
            "scene.entity_delete",
            target,
            [],
        )
        .await;
        assert!(current_scene().components.is_empty());
        history(&session, scene_asset, ProjectCommand::Undo).await;
        assert_eq!(current_scene(), authored_scene);
        history(&session, scene_asset, ProjectCommand::Redo).await;
        assert!(current_scene().entities.is_empty());
        history(&session, scene_asset, ProjectCommand::Undo).await;

        let open_program = session.open_document(program_asset).await.unwrap();
        let target = blueprint
            .decode_graph(&open_program.working.encode(), None)
            .unwrap()
            .0;
        let graph_ref = graph_semantic_ref(program_asset.into_raw(), target);
        let current_definition = || {
            let root = session
                .current_open_document(program_asset)
                .unwrap()
                .working;
            blueprint_editor::working_definition_from_state(root.as_ref()).unwrap()
        };
        let registry = BlueprintNodeRegistry::new();
        let float_kind = registry.definition(NodeTemplate::Float).kind.to_string();
        let add_kind = registry.definition(NodeTemplate::Add).kind.to_string();
        let initial_count = current_definition().graph(target).unwrap().node_count();
        for kind in [&float_kind, &add_kind] {
            edit(
                &session,
                program_asset,
                &mut ids,
                "blueprint.node_create",
                graph_ref.clone(),
                [("blueprint.node_kind", SemanticValue::Text(kind.clone()))],
            )
            .await;
        }
        let definition = current_definition();
        let graph = definition.graph(target).unwrap();
        let [float, add] = graph.nodes().skip(initial_count).collect::<Vec<_>>()[..] else {
            panic!("expected new Float and Add");
        };
        let (float_id, add_id) = (float.id, add.id);
        let source_pin =
            pin_semantic_ref(program_asset.into_raw(), target, float_id, float.pins[0]);
        let target_pin = pin_semantic_ref(program_asset.into_raw(), target, add_id, add.pins[0]);
        edit(
            &session,
            program_asset,
            &mut ids,
            "blueprint.pin_connect",
            source_pin,
            [(
                "blueprint.target_pin",
                SemanticValue::Reference(Box::new(target_pin)),
            )],
        )
        .await;
        assert_eq!(
            current_definition()
                .graph(target)
                .unwrap()
                .connections_iter()
                .count(),
            1
        );
        edit(
            &session,
            program_asset,
            &mut ids,
            "blueprint.node_delete",
            node_semantic_ref(program_asset.into_raw(), target, float_id),
            [],
        )
        .await;
        assert_eq!(
            current_definition()
                .graph(target)
                .unwrap()
                .connections_iter()
                .count(),
            0
        );
        history(&session, program_asset, ProjectCommand::Undo).await;
        assert_eq!(
            current_definition()
                .graph(target)
                .unwrap()
                .connections_iter()
                .count(),
            1
        );
        history(&session, program_asset, ProjectCommand::Redo).await;
        edit(
            &session,
            program_asset,
            &mut ids,
            "blueprint.node_create",
            graph_ref,
            [("blueprint.node_kind", SemanticValue::Text(float_kind))],
        )
        .await;
        let definition = current_definition();
        let graph = definition.graph(target).unwrap();
        let nodes: Vec<_> = graph
            .nodes()
            .skip(initial_count)
            .map(|row| row.id)
            .collect();
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0], add_id);
        assert_ne!(nodes[1], float_id);
        assert_eq!(graph.connections_iter().count(), 0);

        let baseline = session
            .current_open_document(program_asset)
            .unwrap()
            .baseline;
        session
            .save_document_project(baseline, ids.generate())
            .await
            .unwrap();
        drop(session);
        let reopened = provider
            .open_document_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        let scene_body = reopened.open_document(scene_asset).await.unwrap();
        assert_eq!(
            scene.decode(&scene_body.working.encode()).unwrap(),
            authored_scene
        );
        let program = reopened.open_document(program_asset).await.unwrap();
        let definition =
            blueprint_editor::working_definition_from_state(program.working.as_ref()).unwrap();
        assert_eq!(
            definition
                .graph(target)
                .unwrap()
                .nodes()
                .skip(initial_count)
                .map(|row| row.id)
                .collect::<Vec<_>>(),
            nodes
        );
    });
}
