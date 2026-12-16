#![cfg(not(target_arch = "wasm32"))]

use blueprint_definition::{ConnectionData, NodeData, NodeTemplate, WireRoute};
use blueprint_editor::{GraphTarget, pin_semantic_ref};
use cell_3d::asset::{AssetData, AssetDocument};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_semantics::{SemanticActionRequest, SemanticValue};
use db::{AssetImport, AssetPath};
use scene_editor::{EffectAdapter, effect_asset_kind};
use std::sync::Arc;

#[allow(dead_code)]
#[path = "effect_paging_benchmark/support.rs"]
mod support;

#[test]
fn effect_large_wire_order_survives_undo_redo_and_published_reopen() {
    check_wire_history(false);
}

#[test]
fn compound_move_and_disconnect_are_one_undoable_published_edit() {
    check_wire_history(true);
}

fn check_wire_history(compound: bool) {
    const WIRES: usize = 127;
    let mut ids = SequenceIdGenerator::new(37_782_000);
    let asset = ids.generate();
    let (fixture, _) = support::build_effect_with_embedded_blueprint(&mut ids, asset, 1);
    let mut document = AssetDocument::decode(&fixture).unwrap();
    let AssetData::Effect(effect) = &mut document.data else {
        unreachable!()
    };
    let definition = effect
        .attachment
        .as_mut()
        .unwrap()
        .inline_definition_mut()
        .unwrap();
    let graph = &mut definition.graphs[0];
    let scope = GraphTarget::Definition {
        definition: definition.id,
        graph: graph.id,
    };
    let data = &mut graph.data;
    for index in 0..WIRES {
        data.push_node(
            NodeData::new(ids.generate(), NodeTemplate::Add),
            [200., index as f32 * 24.],
        );
    }
    let source = &data.nodes[0];
    data.connections = (0..WIRES)
        .map(|index| {
            let input = &data.nodes[1 + (index * 31) % WIRES];
            ConnectionData {
                from_node: source.id,
                from_pin: source.pins[0],
                to_node: input.id,
                to_pin: input.pins[0],
            }
        })
        .collect();
    let midpoint = WIRES / 2;
    let removed = data.connections[midpoint].clone();
    let route = ids.generate();
    for (id, connection) in [
        (route, removed.clone()),
        (ids.generate(), data.connections[midpoint + 1].clone()),
    ] {
        data.presentation.routes.insert(
            id,
            WireRoute {
                id,
                connection,
                points: vec![[100., 24.], [150., 48.]],
                name: None,
            },
        );
    }
    let initial = document.encode().unwrap();

    let AssetData::Effect(effect) = &mut document.data else {
        unreachable!()
    };
    let data = &mut effect
        .attachment
        .as_mut()
        .unwrap()
        .inline_definition_mut()
        .unwrap()
        .graphs[0]
        .data;
    data.connections.remove(midpoint);
    data.presentation.routes.remove(&route).unwrap();
    if compound {
        data.presentation
            .nodes
            .get_mut(&removed.to_node)
            .unwrap()
            .position = [100., 200.];
    }
    let after_disconnect = document.encode().unwrap();

    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
        provider
            .register_domain_adapters(vec![Arc::new(EffectAdapter::new())])
            .unwrap();
        let locator = ProjectLocator::DesktopPath(temp.path().join("Topology.cell"));
        let session = ProjectLifecycleCommands::trusted_local(&provider)
            .create_document_project(
                ProjectCreateRequest {
                    name: "Topology".into(),
                    locator: Some(locator.clone()),
                },
                ProjectDocumentInitialState {
                    main: None,
                    assets: vec![AssetImport {
                        id: asset,
                        kind: effect_asset_kind(),
                        path: AssetPath::new("Topology.fx").unwrap(),
                        display_name: "Topology".into(),
                        tags: Default::default(),
                        message: "Import Effect topology fixture".into(),
                        bytes: initial.clone(),
                    }],
                },
            )
            .await
            .unwrap();
        let opened = session.open_document(asset).await.unwrap();
        assert!(opened.working.encode() == initial);
        let mut baseline = opened.baseline;
        let revision = baseline.document_revision();
        let mut request = SemanticActionRequest {
            request_id: ids.generate(),
            target: pin_semantic_ref(asset.into_raw(), scope, removed.to_node, removed.to_pin),
            operation: support::n("blueprint.pin_disconnect"),
            expected_revision: Some(revision),
            dry_run: false,
            arguments: Default::default(),
        };
        if compound {
            let target =
                blueprint_editor::node_semantic_ref(asset.into_raw(), scope, removed.to_node);
            let movement = support::move_request(&mut ids, &target, revision, 0);
            let steps = [movement, request].map(|step| {
                SemanticValue::Object(
                    [
                        (
                            support::n("behavior.operation"),
                            SemanticValue::Text(step.operation.as_str().into()),
                        ),
                        (
                            support::n("behavior.target"),
                            SemanticValue::Reference(Box::new(step.target)),
                        ),
                        (
                            support::n("behavior.arguments"),
                            SemanticValue::Object(step.arguments),
                        ),
                    ]
                    .into(),
                )
            });
            request = SemanticActionRequest {
                request_id: ids.generate(),
                target: blueprint_editor::graph_semantic_ref(asset.into_raw(), scope),
                operation: support::n("behavior.graph_actions"),
                expected_revision: Some(revision),
                dry_run: false,
                arguments: [(
                    support::n("behavior.actions"),
                    SemanticValue::List(steps.into()),
                )]
                .into(),
            };
        }
        for (command, expected) in [
            (
                ProjectCommand::ApplySemanticAction { asset, request },
                &after_disconnect,
            ),
            (ProjectCommand::Undo, &initial),
            (ProjectCommand::Redo, &after_disconnect),
        ] {
            let step = session
                .execute_document_command(baseline, command)
                .await
                .unwrap();
            baseline = step.baseline;
            assert!(
                session
                    .current_open_document(asset)
                    .unwrap()
                    .working
                    .encode()
                    == *expected
            );
            session.flush_document_recovery().await.unwrap();
            session
                .acknowledge_observed_command_result(step.result)
                .await
                .unwrap();
        }
        let saved = session
            .save_document_project(baseline, ids.generate())
            .await
            .unwrap();
        session.flush_document_recovery().await.unwrap();
        session
            .acknowledge_observed_command_result(saved.result)
            .await
            .unwrap();
        drop(session);

        let reopened = provider
            .open_document_project(locator, ProjectAccessMode::Writable)
            .await
            .unwrap();
        assert!(
            reopened
                .open_document(asset)
                .await
                .unwrap()
                .working
                .encode()
                == after_disconnect
        );
        assert!(
            reopened
                .open_saved_document(asset)
                .await
                .unwrap()
                .working
                .encode()
                == after_disconnect
        );
    });
}
