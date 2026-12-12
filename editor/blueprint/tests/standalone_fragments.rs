#![cfg(not(target_arch = "wasm32"))]

use blueprint_editor::{
    AuthorValue, BehaviorAttachment, BlueprintEditor, BlueprintProgramDocument,
    BlueprintProjectAdapter, CollapsedGroup, GraphData, GraphDefinition, GraphTarget,
    LocalVariableDeclaration, NodeProperty, NodeTemplate, PinType, VariableDeclaration,
    author_commands::{BlueprintAuthorPlan, BlueprintEditKind},
    author_signature, behavior, can_copy_fragment_node, can_duplicate_node,
    copy_blueprint_fragment, decode_program, encode_program, graph_semantic_ref, node_semantic_ref,
    organization::{Alignment, OrganizationAxis, OrganizationOperation},
};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::{
    DesktopProjectStoreProvider, ProjectAccessMode, ProjectChange, ProjectCommand,
    ProjectCommandStatus, ProjectCreateRequest, ProjectDocumentCommandReceipt,
    ProjectDocumentInitialState, ProjectDocumentProjectHandle, ProjectDocumentSnapshot,
    ProjectDomainQuery, ProjectLifecycleCommands, ProjectLocator, ProjectStoreProvider,
};
use cell_semantics::{SemanticActionRequest, SemanticChange, SemanticValue};
use db::{AssetId, AssetImport, AssetKind, AssetPath};
use math::Vec2;
use std::{collections::BTreeSet, path::Path, sync::Arc};

fn provider(location: &Path) -> DesktopProjectStoreProvider {
    let provider = DesktopProjectStoreProvider::with_user_state_root(location.join("state"));
    provider
        .register_domain_adapters(vec![Arc::new(BlueprintProjectAdapter::new())])
        .unwrap();
    provider
}

fn locator(location: &Path) -> ProjectLocator {
    ProjectLocator::DesktopPath(location.join("Fragments.cell"))
}

fn graph(snapshot: &ProjectDocumentSnapshot) -> GraphData {
    let doc = decode_program(&snapshot.working.encode()).unwrap();
    doc.attachment
        .inline_definition()
        .unwrap()
        .graph(doc.main_graph)
        .unwrap()
        .clone()
}

fn command(
    snapshot: &ProjectDocumentSnapshot,
    target: GraphTarget,
    kind: BlueprintEditKind,
) -> ProjectCommand {
    let asset = snapshot.asset.id;
    let editor = BlueprintEditor::from_graph_data(&graph(snapshot)).unwrap();
    let plan = BlueprintAuthorPlan::from_kind_for_graph(asset, target, &editor, kind)
        .unwrap()
        .unwrap();
    ProjectCommand::ApplySemanticAction {
        asset,
        request: SemanticActionRequest {
            request_id: SystemIdGenerator.generate(),
            operation: plan.operation.parse().unwrap(),
            target: plan.target,
            arguments: plan.arguments,
            expected_revision: Some(snapshot.baseline.document_revision()),
            dry_run: false,
        },
    }
}

async fn accept(
    session: &ProjectDocumentProjectHandle,
    snapshot: &ProjectDocumentSnapshot,
    command: ProjectCommand,
    history: (usize, usize),
) -> (ProjectDocumentSnapshot, Vec<SemanticChange>) {
    let ProjectDocumentCommandReceipt {
        result, baseline, ..
    } = session
        .execute_document_command(snapshot.baseline, command)
        .await
        .unwrap();
    assert_eq!(
        result.status,
        ProjectCommandStatus::AcceptedInSession,
        "expected history {history:?}"
    );
    assert_eq!(
        baseline.document_revision(),
        snapshot.baseline.document_revision() + 1
    );
    assert_eq!((result.history.undo_len, result.history.redo_len), history);
    let changes = result
        .diff
        .changes
        .iter()
        .find_map(|change| match change {
            ProjectChange::Semantic { asset, diff, .. } if *asset == snapshot.asset.id => {
                Some(diff.changes.clone())
            }
            _ => None,
        })
        .unwrap();
    let next = session.current_open_document(snapshot.asset.id).unwrap();
    assert_eq!(next.baseline, baseline);
    session.flush_document_recovery().await.unwrap();
    (next, changes)
}

#[test]
fn paged_fragments_and_organization_are_atomic_and_reopen_in_business_order() {
    pollster::block_on(async {
        let asset: AssetId = SystemIdGenerator.generate();
        let root = std::env::temp_dir();
        let artifacts = Path::new("/Volumes/App/codex");
        let root = if artifacts.is_dir() && !root.starts_with(artifacts) {
            artifacts.join("cell-blueprint-member-panels-20261212")
        } else {
            root
        };
        let location = root.join(format!("standalone-fragments-{asset}"));
        std::fs::create_dir_all(&location).unwrap();
        let mut behavior = behavior::deterministic_initial_behavior(asset.into_raw());
        let main = behavior.definition.graphs[0].id;
        let target = GraphTarget::Definition {
            definition: behavior.definition.id,
            graph: main,
        };
        let mut editor = BlueprintEditor::new();
        let source = editor.add_node(NodeTemplate::Float, Vec2::ZERO);
        let sink = editor.add_node(NodeTemplate::Add, Vec2::new(320., 100.));
        let outside = editor.add_node(NodeTemplate::Float, Vec2::new(0., 240.));
        editor.connect(source, 0, sink, 0).unwrap();
        editor.connect(outside, 0, sink, 1).unwrap();
        let getter = editor.add_node(NodeTemplate::GetVariable, Vec2::new(640., 0.));
        let setter = editor.add_node(NodeTemplate::SetLocal, Vec2::new(880., 0.));
        let mut ids = vec![sink, source];
        for index in 0..32 {
            ids.push(editor.add_node(NodeTemplate::Boolean, Vec2::new(index as f32 * 200., 480.)));
        }
        let payload = copy_blueprint_fragment(&editor, &ids).unwrap();
        behavior.definition.graphs[0].data = editor.to_graph_data().unwrap();
        let variable = SystemIdGenerator.generate();
        let local = SystemIdGenerator.generate();
        behavior.definition.variables.push(VariableDeclaration {
            id: variable,
            name: "Score".into(),
            data_type: PinType::Integer,
            default: AuthorValue::Integer(0),
        });
        behavior.definition.graphs[0]
            .locals
            .push(LocalVariableDeclaration {
                id: local,
                name: "Scratch".into(),
                data_type: PinType::Integer,
                default: AuthorValue::Integer(0),
            });
        author_signature::configure_nodes(
            &mut behavior.definition,
            &[
                (main, getter, NodeProperty::Variable(Some(variable))),
                (main, setter, NodeProperty::Local(Some(local))),
            ],
            &blueprint::builtin_operation_specs(),
        )
        .unwrap();
        let bound = BlueprintEditor::from_graph_data(&behavior.definition.graphs[0].data).unwrap();
        for id in [getter, setter] {
            assert!(can_duplicate_node(bound.node(id).unwrap()));
            assert!(!can_copy_fragment_node(bound.node(id).unwrap()));
            assert!(copy_blueprint_fragment(&bound, &[id]).is_err());
        }
        let mut grouped = BlueprintEditor::new();
        let member = grouped.add_node(NodeTemplate::Boolean, Vec2::new(100., 55.));
        let group = SystemIdGenerator.generate();
        let mut grouped_data = grouped.to_graph_data().unwrap();
        grouped_data.presentation.groups.insert(
            group,
            CollapsedGroup {
                id: group,
                title: "Group".into(),
                members: vec![member],
                parent: None,
                position: [10., 10.],
                size: [220., 200.],
            },
        );
        let secondary = SystemIdGenerator.generate();
        let grouped_target = GraphTarget::Definition {
            definition: behavior.definition.id,
            graph: secondary,
        };
        behavior.definition.graphs.push(GraphDefinition {
            id: secondary,
            name: "Grouped".into(),
            locals: vec![],
            data: grouped_data,
        });
        let doc = BlueprintProgramDocument::new(
            BehaviorAttachment::from_inline(SystemIdGenerator.generate(), behavior),
            main,
        );
        let store = provider(&location);
        let session = ProjectLifecycleCommands::trusted_local(&store)
            .create_document_project(
                ProjectCreateRequest {
                    name: "Fragments".into(),
                    locator: Some(locator(&location)),
                },
                ProjectDocumentInitialState {
                    main: Some(asset),
                    assets: vec![AssetImport {
                        id: asset,
                        kind: AssetKind::Blueprint,
                        path: AssetPath::new("Fragments.bp").unwrap(),
                        display_name: "Fragments".into(),
                        tags: Default::default(),
                        message: "fragment fixture".into(),
                        bytes: encode_program(&doc).unwrap(),
                    }],
                },
            )
            .await
            .unwrap();
        let initial = session.open_document(asset).await.unwrap();
        let snapshot = session
            .query_document(initial.baseline, ProjectDomainQuery::new(asset))
            .await
            .unwrap()
            .snapshot;
        let graph_ref = graph_semantic_ref(asset.into_raw(), target);
        for op in [
            "blueprint.organize",
            "blueprint.nodes_duplicate",
            "blueprint.fragment_paste",
        ] {
            assert!(
                snapshot.nodes.iter().any(|n| n.reference == graph_ref
                    && n.affordances.iter().any(|a| a.operation.as_str() == op)),
                "{op}"
            );
        }
        let mut graph_query = ProjectDomainQuery::new(asset);
        graph_query.query.scope = Some(graph_semantic_ref(asset.into_raw(), grouped_target));
        let grouped_snapshot = session
            .query_document(initial.baseline, graph_query)
            .await
            .unwrap()
            .snapshot;
        assert!(!grouped_snapshot.nodes.is_empty());
        assert!(!grouped_snapshot.nodes.iter().any(|n| {
            n.affordances
                .iter()
                .any(|a| a.operation.as_str() == "blueprint.organize")
        }));
        let clone = || {
            command(
                &initial,
                target,
                BlueprintEditKind::Clone {
                    node: getter,
                    position: Vec2::new(40., 60.),
                },
            )
        };
        let preview = session
            .prepare_document_command(initial.baseline, SystemIdGenerator.generate(), clone())
            .await
            .unwrap();
        drop(preview);
        assert_eq!(
            session.current_open_document(asset).unwrap().baseline,
            initial.baseline
        );
        assert_eq!(
            session.document_history(initial.baseline).unwrap().undo_len,
            0
        );
        let (cloned, _) = accept(&session, &initial, clone(), (1, 0)).await;
        assert!(
            session
                .execute_document_command(initial.baseline, clone())
                .await
                .is_err()
        );
        let one = graph(&cloned);
        assert_eq!(one.nodes.len(), editor.nodes.len() + 1);
        assert_eq!(one.connections.len(), 2);
        let copy = one.nodes.last().unwrap();
        assert_eq!(one.node_presentation(copy).position, [40., 60.]);
        assert!(copy.title.ends_with(" Copy"));
        assert_ne!(copy.id, getter);
        assert_eq!(copy.property, NodeProperty::Variable(Some(variable)));
        assert_ne!(
            copy.pins,
            one.nodes.iter().find(|n| n.id == getter).unwrap().pins
        );
        let duplicate = || {
            command(
                &cloned,
                target,
                BlueprintEditKind::DuplicateMany {
                    nodes: vec![sink, source, setter],
                    offset: Vec2::new(40., 80.),
                },
            )
        };
        let mut foreign = duplicate();
        let ProjectCommand::ApplySemanticAction { request, .. } = &mut foreign else {
            unreachable!()
        };
        let SemanticValue::List(values) = request.arguments.get_mut("blueprint.nodes").unwrap()
        else {
            unreachable!()
        };
        values[1] = SemanticValue::Reference(Box::new(node_semantic_ref(
            SystemIdGenerator.generate::<AssetId>().into_raw(),
            target,
            source,
        )));
        let paste = |snapshot, payload| {
            command(
                snapshot,
                target,
                BlueprintEditKind::Paste {
                    payload,
                    offset: Vec2::new(200., 600.),
                },
            )
        };
        let mut malformed: serde_json::Value = serde_json::from_str(&payload).unwrap();
        malformed["nodes"][1]["pins"][0] = malformed["nodes"][0]["pins"][0].clone();
        for rejected in [
            foreign,
            command(
                &cloned,
                target,
                BlueprintEditKind::DuplicateMany {
                    nodes: vec![source, member],
                    offset: Vec2::ZERO,
                },
            ),
            command(
                &cloned,
                grouped_target,
                BlueprintEditKind::Organize {
                    operation: OrganizationOperation::AutoArrange {
                        axis: OrganizationAxis::Horizontal,
                        nodes: vec![member],
                        spacing: [60., 80.],
                    },
                },
            ),
            command(
                &cloned,
                target,
                BlueprintEditKind::Organize {
                    operation: OrganizationOperation::Align {
                        alignment: Alignment::Left,
                        nodes: vec![source, source],
                    },
                },
            ),
            paste(&cloned, malformed.to_string()),
            paste(&cloned, "x".repeat(1024 * 1024 + 1)),
            command(
                &cloned,
                target,
                BlueprintEditKind::Organize {
                    operation: OrganizationOperation::Expand {
                        id: SystemIdGenerator.generate(),
                    },
                },
            ),
        ] {
            assert!(
                session
                    .execute_document_command(cloned.baseline, rejected)
                    .await
                    .is_err()
            );
            assert_eq!(
                session.current_open_document(asset).unwrap().baseline,
                cloned.baseline
            );
            assert_eq!(
                session.document_history(cloned.baseline).unwrap().undo_len,
                1
            );
        }
        let (duplicated, changes) = accept(&session, &cloned, duplicate(), (2, 0)).await;
        let two = graph(&duplicated);
        let pair = &two.nodes[one.nodes.len()..];
        assert_eq!(pair.len(), 3);
        assert_eq!(pair[2].property, NodeProperty::Local(Some(local)));
        assert_eq!(pair[0].template, NodeTemplate::Add);
        let edge = two.connections.last().unwrap();
        assert_eq!((edge.from_node, edge.to_node), (pair[1].id, pair[0].id));
        assert_eq!(
            (edge.from_pin, edge.to_pin),
            (pair[1].pins[0], pair[0].pins[0])
        );
        assert_eq!(changes.iter().filter(|c| matches!(c, SemanticChange::RelationAdded {relation} if relation.kind.as_str() == "blueprint.connected_to")).count(), 1);
        for key in [
            "behavior.node_record",
            "behavior.node_presentation",
            "behavior.node_order_anchor",
            "behavior.connection_record",
            "behavior.connection_order_anchor",
            "blueprint.connection_count",
            "blueprint.node_count",
        ] {
            assert!(changes.iter().any(|c| matches!(c, SemanticChange::PropertyChanged {property, ..} if property.as_str() == key)), "{key}");
        }
        let (pasted, forward) =
            accept(&session, &duplicated, paste(&duplicated, payload), (3, 0)).await;
        let three = graph(&pasted);
        assert_eq!(three.nodes.len(), two.nodes.len() + ids.len());
        assert_eq!(three.connections.len(), 4);
        assert_eq!(
            three
                .nodes
                .iter()
                .map(|n| n.id)
                .collect::<BTreeSet<_>>()
                .len(),
            three.nodes.len()
        );
        let pins: Vec<_> = three.nodes.iter().flat_map(|n| n.pins.iter()).collect();
        assert_eq!(pins.iter().collect::<BTreeSet<_>>().len(), pins.len());
        let (undone, reverse) = accept(&session, &pasted, ProjectCommand::Undo, (2, 1)).await;
        assert_eq!(undone.working.encode(), duplicated.working.encode());
        assert!(reverse.iter().any(|c| matches!(c, SemanticChange::RelationRemoved {relation} if relation.kind.as_str() == "blueprint.connected_to")));
        let (redone, again) = accept(&session, &undone, ProjectCommand::Redo, (3, 0)).await;
        assert_eq!(again, forward);
        assert_eq!(redone.working.encode(), pasted.working.encode());
        let align = |snapshot| {
            command(
                snapshot,
                target,
                BlueprintEditKind::Organize {
                    operation: OrganizationOperation::Align {
                        nodes: vec![pair[0].id, pair[1].id],
                        alignment: Alignment::Top,
                    },
                },
            )
        };
        let (aligned, _) = accept(&session, &redone, align(&redone), (4, 0)).await;
        let geometry = graph(&aligned);
        assert_eq!(geometry.presentation.nodes[&pair[0].id].position[1], 80.);
        assert_eq!(
            geometry.presentation.nodes.get(&source),
            three.presentation.nodes.get(&source)
        );
        assert_eq!(geometry.connections, three.connections);
        let noop = session
            .execute_document_command(aligned.baseline, align(&aligned))
            .await
            .unwrap();
        assert_eq!(noop.baseline, aligned.baseline);
        assert!(noop.result.diff.changes.is_empty());
        assert_eq!(noop.result.history.undo_len, 4);

        let saved = session
            .save_document_project(aligned.baseline, SystemIdGenerator.generate())
            .await
            .unwrap();
        assert_eq!(saved.result.status, ProjectCommandStatus::Applied);
        let current = session.current_open_document(asset).unwrap();
        let arrange = command(
            &current,
            target,
            BlueprintEditKind::Organize {
                operation: OrganizationOperation::AutoArrange {
                    nodes: vec![pair[0].id, pair[1].id],
                    axis: OrganizationAxis::Horizontal,
                    spacing: [96., 120.],
                },
            },
        );
        let (recovery, _) = accept(&session, &current, arrange, (5, 0)).await;
        let arranged = graph(&recovery);
        assert_eq!(
            arranged.presentation.nodes[&pair[0].id].position[0],
            40. + arranged.presentation.nodes[&pair[1].id].size[0] + 96.
        );
        let distribute = command(
            &recovery,
            target,
            BlueprintEditKind::Organize {
                operation: OrganizationOperation::Distribute {
                    nodes: pair.iter().map(|row| row.id).collect(),
                    axis: OrganizationAxis::Horizontal,
                },
            },
        );
        let (recovery, _) = accept(&session, &recovery, distribute, (6, 0)).await;
        let layout = graph(&recovery).presentation.nodes;
        let gap = |left: usize, right: usize| {
            let first = &layout[&pair[left].id];
            layout[&pair[right].id].position[0] - first.position[0] - first.size[0]
        };
        assert_eq!(gap(1, 0), gap(0, 2));
        std::fs::write(location.join("saved.bp"), current.working.encode()).unwrap();
        std::fs::write(location.join("recovery.bp"), recovery.working.encode()).unwrap();
        drop(session);
        drop(store);
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "fragments_cold_open_child"])
            .env("CELL_FRAGMENTS_COLD_ROOT", &location)
            .env("CELL_FRAGMENTS_COLD_ASSET", asset.to_string())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "cold reopen failed\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::remove_dir_all(location).unwrap();
    });
}

#[test]
#[ignore = "subprocess entry for the standalone fragment test"]
fn fragments_cold_open_child() {
    pollster::block_on(async {
        let location =
            std::path::PathBuf::from(std::env::var_os("CELL_FRAGMENTS_COLD_ROOT").unwrap());
        let asset = std::env::var("CELL_FRAGMENTS_COLD_ASSET")
            .unwrap()
            .parse()
            .unwrap();
        let session = provider(&location)
            .open_document_project(locator(&location), ProjectAccessMode::Writable)
            .await
            .unwrap();
        let saved = session.open_saved_document(asset).await.unwrap();
        let current = session.open_document(asset).await.unwrap();
        assert_eq!(
            saved.working.encode(),
            std::fs::read(location.join("saved.bp")).unwrap()
        );
        assert_eq!(
            current.working.encode(),
            std::fs::read(location.join("recovery.bp")).unwrap()
        );
        assert!(current.dirty);
        assert_eq!(
            session.document_history(current.baseline).unwrap().undo_len,
            0
        );
    });
}
