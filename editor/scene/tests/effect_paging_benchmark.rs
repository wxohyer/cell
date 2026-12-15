#![cfg(not(target_arch = "wasm32"))]

use blueprint_definition::{
    BehaviorAttachment, BehaviorSlot, BehaviorSource, BlueprintDefinition, GraphData,
    GraphDefinition, NodeData, NodeTemplate,
};
use blueprint_editor::{GraphTarget, node_semantic_ref};
use cell_3d::asset::{AssetData, AssetDocument};
use cell_3d::document::{PrefabDocument, SceneDocument};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_semantics::*;
use db::*;
use scene_editor::*;
use std::{collections::BTreeMap, sync::Arc, time::Instant};

const CAMPFIRE: &[u8] = include_bytes!("../../../three_d/src/effects/fixtures/campfire.fx");

fn n(s: &str) -> SemanticName {
    s.parse().unwrap()
}

fn build_inline_definition(
    ids: &mut SequenceIdGenerator,
    asset: AssetId,
    node_count: usize,
) -> (BlueprintDefinition, SemanticRef) {
    let def_id = ids.generate();
    let graph_id = ids.generate();
    let mut definition = BlueprintDefinition::new(def_id);
    let mut data = GraphData::default();
    let mut first_node = None;
    for i in 0..node_count {
        let node_id = ids.generate();
        if first_node.is_none() {
            first_node = Some(node_id);
        }
        let mut node = NodeData::new(node_id, NodeTemplate::Float);
        node.title = format!("Param_{i:03}");
        data.push_node(node, [(i % 12) as f32 * 180.0, (i / 12) as f32 * 120.0]);
    }
    definition.graphs.push(GraphDefinition {
        id: graph_id,
        name: "Main".into(),
        locals: vec![],
        data,
    });
    let target = node_semantic_ref(
        asset.into_raw(),
        GraphTarget::Definition {
            definition: def_id,
            graph: graph_id,
        },
        first_node.unwrap(),
    );
    (definition, target)
}

fn build_effect_with_embedded_blueprint(
    ids: &mut SequenceIdGenerator,
    asset: AssetId,
    node_count: usize,
) -> (Vec<u8>, SemanticRef) {
    let mut doc = AssetDocument::decode(CAMPFIRE).unwrap();
    let AssetData::Effect(effect) = &mut doc.data else {
        panic!("expected effect");
    };
    let (definition, target) = build_inline_definition(ids, asset, node_count);
    effect.attachment = Some(BehaviorAttachment {
        slot_id: ids.generate(),
        source: BehaviorSource::Inline {
            definition: Box::new(definition),
        },
        slot: BehaviorSlot::default(),
    });
    (doc.encode().unwrap(), target)
}

fn move_request(
    ids: &mut SequenceIdGenerator,
    target: &SemanticRef,
    revision: u64,
    step: usize,
) -> SemanticActionRequest {
    SemanticActionRequest {
        request_id: ids.generate(),
        target: target.clone(),
        operation: n("blueprint.node_move"),
        expected_revision: Some(revision),
        dry_run: false,
        arguments: BTreeMap::from([
            (
                n("blueprint.position_x"),
                SemanticValue::Number(100.0 + step as f64 * 4.0),
            ),
            (
                n("blueprint.position_y"),
                SemanticValue::Number(200.0 + step as f64 * 2.0),
            ),
        ]),
    }
}

fn apply_splices_to_pages(pages: &mut ProjectDocumentPages, splices: Vec<ProjectDocumentPageSplice>) {
    for splice in splices.into_iter().rev() {
        let end = splice.start + splice.remove;
        pages.groups.splice(splice.start..end, splice.insert);
    }
}

fn dir_or_file_size(path: &std::path::Path) -> u64 {
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.is_file() {
            return meta.len();
        }
        if meta.is_dir() {
            let mut total = 0;
            if let Ok(entries) = std::fs::read_dir(path) {
                for entry in entries.flatten() {
                    total += dir_or_file_size(&entry.path());
                }
            }
            return total;
        }
    }
    0
}

#[test]
fn benchmark_effect_embedded_blueprint_paging_and_disk_growth() {
    let mut ids = SequenceIdGenerator::new(910_000);
    let asset: AssetId = ids.generate();
    let kind = effect_asset_kind();
    let adapter = EffectAdapter::new();
    let node_count = 96;
    let edits = 50;

    let (initial_bytes, move_target) =
        build_effect_with_embedded_blueprint(&mut ids, asset, node_count);
    println!("\n=== Effect Embedded Blueprint Benchmark ({node_count} nodes, {edits} edits) ===");
    println!("Canonical JSON size: {} bytes", initial_bytes.len());

    let t0 = Instant::now();
    let mut pages = adapter
        .encode_document_pages(asset, &kind, &initial_bytes)
        .unwrap();
    let encode_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let initial_page_groups = pages.groups.len();
    let initial_page_bytes: usize = pages
        .groups
        .iter()
        .flat_map(|g| g.chunks.iter())
        .map(Vec::len)
        .sum();

    let open_iters = 20;
    let t_open = Instant::now();
    let mut working = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    for _ in 1..open_iters {
        working = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    }
    let avg_open_ms = t_open.elapsed().as_secs_f64() * 1000.0 / open_iters as f64;

    let project: ProjectId = ids.generate();
    let mut total_splice_bytes = 0usize;
    let mut total_splice_groups = 0usize;
    let t_moves = Instant::now();
    for step in 0..edits {
        let req = move_request(&mut ids, &move_target, step as u64, step);
        let ctx = ProjectDomainPrepareContext::new(
            project,
            asset,
            ids.generate(),
            ProjectEditCursor {
                session: ids.generate(),
                seq: 1,
            },
        );
        let changes = adapter
            .prepare_document_page_changes(asset, step as u64, &working, &pages, &req, &ctx)
            .unwrap();
        for splice in &changes.splices {
            total_splice_groups += splice.insert.len();
            total_splice_bytes += splice
                .insert
                .iter()
                .flat_map(|g| g.chunks.iter())
                .map(Vec::len)
                .sum::<usize>();
        }
        apply_splices_to_pages(&mut pages, changes.splices);
        working = changes.candidate;
    }
    let avg_move_ms = t_moves.elapsed().as_secs_f64() * 1000.0 / edits as f64;
    let avg_move_splice_bytes = total_splice_bytes / edits;
    let avg_move_splice_groups = total_splice_groups as f64 / edits as f64;

    let expected_moved = working.encode();
    assert_eq!(working.encoded_size_upper_bound(), expected_moved.len());
    assert!(
        adapter
            .open_document_pages(asset, &kind, &pages)
            .unwrap()
            .encode()
            == expected_moved
    );
    let mut body_splice_bytes = 0usize;
    let body_edits = 10;
    let t_body = Instant::now();
    for step in 0..body_edits {
        let mut doc = AssetDocument::decode(&working.encode()).unwrap();
        let AssetData::Effect(fx) = &mut doc.data else {
            unreachable!();
        };
        fx.seed += 1;
        let rev = (edits + step) as u64;
        let req = SemanticActionRequest {
            request_id: ids.generate(),
            target: effect_root_ref(asset),
            operation: n("effect.replace_document"),
            expected_revision: Some(rev),
            dry_run: false,
            arguments: BTreeMap::from([(
                n("effect.document"),
                SemanticValue::Text(String::from_utf8(doc.encode().unwrap()).unwrap()),
            )]),
        };
        let ctx = ProjectDomainPrepareContext::new(
            project,
            asset,
            ids.generate(),
            ProjectEditCursor {
                session: ids.generate(),
                seq: 1,
            },
        );
        let changes = adapter
            .prepare_document_page_changes(asset, rev, &working, &pages, &req, &ctx)
            .unwrap();
        for splice in &changes.splices {
            body_splice_bytes += splice
                .insert
                .iter()
                .flat_map(|g| g.chunks.iter())
                .map(Vec::len)
                .sum::<usize>();
        }
        apply_splices_to_pages(&mut pages, changes.splices);
        working = changes.candidate;
    }
    let avg_body_ms = t_body.elapsed().as_secs_f64() * 1000.0 / body_edits as f64;
    let avg_body_splice_bytes = body_splice_bytes / body_edits;

    let (disk_initial, disk_after_edits, e2e_avg_edit_ms, e2e_reopen_ms) =
        pollster::block_on(async {
            let temp = tempfile::tempdir().unwrap();
            let provider =
                DesktopProjectStoreProvider::with_user_state_root(temp.path().join("state"));
            provider
                .register_domain_adapters(vec![Arc::new(EffectAdapter::new())])
                .unwrap();
            let path = temp.path().join("EffectBench.cell");
            let lifecycle = ProjectLifecycleCommands::trusted_local(&provider);
            let session = lifecycle
                .create_document_project(
                    ProjectCreateRequest {
                        name: "EffectBench".into(),
                        locator: Some(ProjectLocator::DesktopPath(path.clone())),
                    },
                    ProjectDocumentInitialState {
                        main: None,
                        assets: vec![AssetImport {
                            id: asset,
                            kind: effect_asset_kind(),
                            path: AssetPath::new("Bench.fx").unwrap(),
                            display_name: "Bench".into(),
                            tags: Default::default(),
                            message: "Import Effect benchmark".into(),
                            bytes: initial_bytes.clone(),
                        }],
                    },
                )
                .await
                .unwrap();
            let disk_initial = dir_or_file_size(&path);

            let opened = session.open_document(asset).await.unwrap();
            let mut baseline = opened.baseline;
            let t_e2e = Instant::now();
            for step in 0..edits {
                let rev = session
                    .current_open_document(asset)
                    .unwrap()
                    .baseline
                    .document_revision();
                let req = move_request(&mut ids, &move_target, rev, step);
                let cmd = ProjectCommand::ApplySemanticAction {
                    asset,
                    request: req,
                };
                let accepted = session
                    .execute_document_command(baseline, cmd)
                    .await
                    .unwrap();
                baseline = accepted.baseline;
                session.flush_document_recovery().await.unwrap();
                session
                    .acknowledge_observed_command_result(accepted.result)
                    .await
                    .unwrap();
            }
            session.flush_document_recovery().await.unwrap();
            let e2e_avg_edit_ms = t_e2e.elapsed().as_secs_f64() * 1000.0 / edits as f64;
            let disk_after_edits = dir_or_file_size(&path);
            let authored = || {
                session
                    .current_open_document(asset)
                    .unwrap()
                    .working
                    .encode()
            };
            assert!(authored() == expected_moved);
            let observe = async |result| {
                session.flush_document_recovery().await.unwrap();
                session
                    .acknowledge_observed_command_result(result)
                    .await
                    .unwrap();
            };
            let undone = session
                .execute_document_command(baseline, ProjectCommand::Undo)
                .await
                .unwrap();
            let expected_saved = authored();
            assert!(expected_saved != expected_moved);
            observe(undone.result).await;
            let saved = session
                .save_document_project(undone.baseline, ids.generate())
                .await
                .unwrap();
            observe(saved.result).await;
            let redone = session
                .execute_document_command(saved.baseline, ProjectCommand::Redo)
                .await
                .unwrap();
            assert!(authored() == expected_moved);
            observe(redone.result).await;
            drop(session);

            let t_reopen = Instant::now();
            let reopened = provider
                .open_document_project(
                    ProjectLocator::DesktopPath(path.clone()),
                    ProjectAccessMode::Writable,
                )
                .await
                .unwrap();
            let reopened_doc = reopened.open_document(asset).await.unwrap();
            let e2e_reopen_ms = t_reopen.elapsed().as_secs_f64() * 1000.0;

            assert!(reopened_doc.working.encode() == expected_moved);
            assert!(
                reopened
                    .open_saved_document(asset)
                    .await
                    .unwrap()
                    .working
                    .encode()
                    == expected_saved
            );
            assert_eq!(
                reopened
                    .document_history(reopened_doc.baseline)
                    .unwrap()
                    .undo_len,
                0
            );
            (
                disk_initial,
                disk_after_edits,
                e2e_avg_edit_ms,
                e2e_reopen_ms,
            )
        });

    println!("Page groups (initial): {initial_page_groups} ({initial_page_bytes} bytes)");
    println!("encode_document_pages: {encode_ms:.2} ms");
    println!("open_document_pages (avg/{open_iters}): {avg_open_ms:.2} ms");
    println!(
        "blueprint.node_move (avg/{edits}): {avg_move_ms:.2} ms | splice: {avg_move_splice_bytes} bytes ({avg_move_splice_groups:.1} groups)"
    );
    println!(
        "effect.replace_document (avg/{body_edits}): {avg_body_ms:.2} ms | splice: {avg_body_splice_bytes} bytes"
    );
    println!(
        "Disk .cell size: initial={} bytes -> after {} edits={} bytes (growth={:.2}x, +{} bytes)",
        disk_initial,
        edits,
        disk_after_edits,
        disk_after_edits as f64 / disk_initial.max(1) as f64,
        disk_after_edits.saturating_sub(disk_initial),
    );
    println!("E2E session edit (avg/{edits}): {e2e_avg_edit_ms:.2} ms");
    println!("E2E project + fx reopen: {e2e_reopen_ms:.2} ms");
    println!("========================================================================\n");

    assert!(initial_page_groups >= 5, "embedded blueprint > 32 nodes must be paged");
    assert!(avg_move_splice_bytes < 20 * 1024, "node move splice too large: {avg_move_splice_bytes}");
    assert!(avg_body_splice_bytes < 8 * 1024, "effect body edit must not rewrite blueprint pages: {avg_body_splice_bytes}");
}

#[test]
fn benchmark_scene_and_prefab_embedded_blueprint_paging_standard() {
    let mut ids = SequenceIdGenerator::new(930_000);
    let project: ProjectId = ids.generate();
    let node_count = 96;
    let edits = 50;

    // 1. Scene benchmark
    let scene_asset: AssetId = ids.generate();
    let scene_adapter = SceneProjectAdapter::new();
    let mut scene = SceneDocument::new("BenchScene");
    let root_id = scene.create_entity(&mut ids, None, "Root").expect("create root");
    let (def, scene_move_target) = build_inline_definition(&mut ids, scene_asset, node_count);
    scene.attachment = Some(BehaviorAttachment {
        slot_id: ids.generate(),
        source: BehaviorSource::Inline {
            definition: Box::new(def),
        },
        slot: BehaviorSlot::default(),
    });
    let scene_bytes = scene_adapter.encode(&scene).unwrap();
    let mut scene_pages = scene_adapter
        .encode_document_pages(scene_asset, &AssetKind::Scene, &scene_bytes)
        .unwrap();
    let scene_groups = scene_pages.groups.len();
    let mut scene_working = scene_adapter
        .open_document_pages(scene_asset, &AssetKind::Scene, &scene_pages)
        .unwrap();

    let mut scene_splice_bytes = 0usize;
    let t_scene = Instant::now();
    for step in 0..edits {
        let req = move_request(&mut ids, &scene_move_target, step as u64, step);
        let ctx = ProjectDomainPrepareContext::new(
            project,
            scene_asset,
            ids.generate(),
            ProjectEditCursor {
                session: ids.generate(),
                seq: 1,
            },
        );
        let changes = scene_adapter
            .prepare_document_page_changes(
                scene_asset,
                step as u64,
                &scene_working,
                &scene_pages,
                &req,
                &ctx,
            )
            .unwrap();
        for splice in &changes.splices {
            scene_splice_bytes += splice
                .insert
                .iter()
                .flat_map(|g| g.chunks.iter())
                .map(Vec::len)
                .sum::<usize>();
        }
        apply_splices_to_pages(&mut scene_pages, changes.splices);
        scene_working = changes.candidate;
    }
    let scene_move_ms = t_scene.elapsed().as_secs_f64() * 1000.0 / edits as f64;
    let scene_avg_splice = scene_splice_bytes / edits;

    // Scene host edit must not rewrite blueprint pages
    let rename_req = SemanticActionRequest {
        request_id: ids.generate(),
        target: entity_ref(scene_asset, root_id),
        operation: n("scene.entity_rename"),
        expected_revision: Some(edits as u64),
        dry_run: false,
        arguments: BTreeMap::from([(n("scene.name"), SemanticValue::Text("RootRenamed".into()))]),
    };
    let ctx = ProjectDomainPrepareContext::new(
        project,
        scene_asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 1,
        },
    );
    let rename_changes = scene_adapter
        .prepare_document_page_changes(
            scene_asset,
            edits as u64,
            &scene_working,
            &scene_pages,
            &rename_req,
            &ctx,
        )
        .unwrap();
    let scene_host_splice: usize = rename_changes
        .splices
        .iter()
        .flat_map(|sp| sp.insert.iter())
        .flat_map(|g| g.chunks.iter())
        .map(Vec::len)
        .sum();
    apply_splices_to_pages(&mut scene_pages, rename_changes.splices);
    let reopened_scene = scene_adapter
        .open_document_pages(scene_asset, &AssetKind::Scene, &scene_pages)
        .unwrap();
    assert_eq!(reopened_scene.encode(), rename_changes.candidate.encode());

    // 2. Prefab benchmark
    let prefab_asset: AssetId = ids.generate();
    let prefab_adapter = PrefabProjectAdapter::new();
    let mut prefab_scene = SceneDocument::new("BenchPrefab");
    let prefab_root = prefab_scene.create_entity(&mut ids, None, "PrefabRoot").expect("create prefab root");
    let (pdef, prefab_move_target) = build_inline_definition(&mut ids, prefab_asset, node_count);
    prefab_scene.attachment = Some(BehaviorAttachment {
        slot_id: ids.generate(),
        source: BehaviorSource::Inline {
            definition: Box::new(pdef),
        },
        slot: BehaviorSlot::default(),
    });
    let prefab = PrefabDocument {
        schema_id: "cell.prefab".into(),
        schema_version: prefab_scene.schema_version,
        root: prefab_root,
        scene: prefab_scene,
    };
    let prefab_bytes = prefab_adapter.encode(&prefab).unwrap();
    let mut prefab_pages = prefab_adapter
        .encode_document_pages(prefab_asset, &AssetKind::Prefab, &prefab_bytes)
        .unwrap();
    let prefab_groups = prefab_pages.groups.len();
    let mut prefab_working = prefab_adapter
        .open_document_pages(prefab_asset, &AssetKind::Prefab, &prefab_pages)
        .unwrap();

    let mut prefab_splice_bytes = 0usize;
    let t_prefab = Instant::now();
    for step in 0..edits {
        let req = move_request(&mut ids, &prefab_move_target, step as u64, step);
        let ctx = ProjectDomainPrepareContext::new(
            project,
            prefab_asset,
            ids.generate(),
            ProjectEditCursor {
                session: ids.generate(),
                seq: 1,
            },
        );
        let changes = prefab_adapter
            .prepare_document_page_changes(
                prefab_asset,
                step as u64,
                &prefab_working,
                &prefab_pages,
                &req,
                &ctx,
            )
            .unwrap();
        for splice in &changes.splices {
            prefab_splice_bytes += splice
                .insert
                .iter()
                .flat_map(|g| g.chunks.iter())
                .map(Vec::len)
                .sum::<usize>();
        }
        apply_splices_to_pages(&mut prefab_pages, changes.splices);
        prefab_working = changes.candidate;
    }
    let prefab_move_ms = t_prefab.elapsed().as_secs_f64() * 1000.0 / edits as f64;
    let prefab_avg_splice = prefab_splice_bytes / edits;

    let prefab_rename = SemanticActionRequest {
        request_id: ids.generate(),
        target: prefab_entity_ref(prefab_asset, prefab_root),
        operation: n("prefab.entity_rename"),
        expected_revision: Some(edits as u64),
        dry_run: false,
        arguments: BTreeMap::from([(n("prefab.name"), SemanticValue::Text("PrefabRootRenamed".into()))]),
    };
    let ctx = ProjectDomainPrepareContext::new(
        project,
        prefab_asset,
        ids.generate(),
        ProjectEditCursor {
            session: ids.generate(),
            seq: 1,
        },
    );
    let prefab_rename_changes = prefab_adapter
        .prepare_document_page_changes(
            prefab_asset,
            edits as u64,
            &prefab_working,
            &prefab_pages,
            &prefab_rename,
            &ctx,
        )
        .unwrap();
    let prefab_host_splice: usize = prefab_rename_changes
        .splices
        .iter()
        .flat_map(|sp| sp.insert.iter())
        .flat_map(|g| g.chunks.iter())
        .map(Vec::len)
        .sum();
    apply_splices_to_pages(&mut prefab_pages, prefab_rename_changes.splices);
    let reopened_prefab = prefab_adapter
        .open_document_pages(prefab_asset, &AssetKind::Prefab, &prefab_pages)
        .unwrap();
    assert_eq!(
        reopened_prefab.encode(),
        prefab_rename_changes.candidate.encode()
    );

    println!("\n=== Scene & Prefab Embedded Blueprint Benchmark ({node_count} nodes, {edits} edits) ===");
    println!(
        "Scene : json={}B | groups={} | node_move={:.2}ms (splice={}B) | entity_rename splice={}B",
        scene_bytes.len(),
        scene_groups,
        scene_move_ms,
        scene_avg_splice,
        scene_host_splice
    );
    println!(
        "Prefab: json={}B | groups={} | node_move={:.2}ms (splice={}B) | entity_rename splice={}B",
        prefab_bytes.len(),
        prefab_groups,
        prefab_move_ms,
        prefab_avg_splice,
        prefab_host_splice
    );
    println!("========================================================================\n");

    assert!(scene_groups >= 6, "scene >32-node embedded blueprint must be paged");
    assert!(prefab_groups >= 6, "prefab >32-node embedded blueprint must be paged");
    assert!(scene_avg_splice < 20 * 1024);
    assert!(prefab_avg_splice < 20 * 1024);
    assert!(scene_host_splice < 4 * 1024);
    assert!(prefab_host_splice < 4 * 1024);
}

#[path = "effect_paging_benchmark/regressions.rs"]
mod regressions;
