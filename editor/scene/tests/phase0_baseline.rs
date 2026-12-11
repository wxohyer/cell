//! Phase 0 baseline measurements for 1k and 10k entity scenes.
//! Run with: `cargo test --offline -p scene_editor --test phase0_baseline -- --ignored --nocapture`

use cell_3d::document::{SceneDocument, SceneTransform};
use cell_3d::projection::{ProjectionLimits, SceneProjectionResources, project_static_scene};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectRevision;
use db::{AssetId, ProjectId};
use scene_editor::{SceneProjectAdapter, SceneResourceSnapshot, SceneRootKind, SceneRuntimeSnapshot};
use std::sync::Arc;
use std::time::Instant;

fn build_scene(entity_count: usize) -> (SceneDocument, cell_3d::document::SceneEntityId) {
    let mut ids = SequenceIdGenerator::new(1);
    let mut scene = SceneDocument::new(format!("Baseline {entity_count}"));
    let mut first = None;
    for i in 0..entity_count {
        let id = scene
            .create_entity(&mut ids, None, format!("Entity_{i:05}"))
            .unwrap();
        scene
            .set_transform(
                id,
                SceneTransform {
                    translation: [i as f64 * 0.5, 0.0, 0.0],
                    ..SceneTransform::default()
                },
            )
            .unwrap();
        if first.is_none() {
            first = Some(id);
        }
    }
    (scene, first.unwrap())
}

fn measure_scale(entity_count: usize) {
    let mut ids = SequenceIdGenerator::new(900_000);
    let project: ProjectId = ids.generate();
    let asset: AssetId = ids.generate();
    let adapter = SceneProjectAdapter::new();

    let (mut scene, first_entity) = build_scene(entity_count);
    let encoded_pretty = adapter.encode(&scene).unwrap();

    let limits = ProjectionLimits {
        max_document_entities: entity_count.max(16_384),
        max_document_components: (entity_count * 4).max(65_536),
        max_expanded_entities: entity_count.max(16_384),
        max_draws: (entity_count * 2).max(32_768),
        ..ProjectionLimits::default()
    };

    let t_proj = Instant::now();
    let projection =
        project_static_scene(&scene, &SceneProjectionResources::default(), limits, &|| false)
            .unwrap();
    let proj_ms = t_proj.elapsed().as_secs_f64() * 1000.0;

    let mut runtime =
        SceneRuntimeSnapshot::from_scene_document(project, asset, SceneRootKind::Scene, scene.clone())
            .unwrap();
    runtime.projection = projection;
    let snapshot = SceneResourceSnapshot {
        runtime: Arc::new(runtime),
        project_revision: ProjectRevision::new(1),
        author_revision: 1,
        author_dirty: false,
        provenance: None,
        stats: Default::default(),
    };
    // Keep a second Arc clone alive to simulate a shared snapshot (preview/runtime holding a ref).
    let _shared_holder = snapshot.runtime.clone();

    scene
        .set_transform(
            first_entity,
            SceneTransform {
                translation: [42.0, 1.0, -3.0],
                ..SceneTransform::default()
            },
        )
        .unwrap();
    let edited_bytes = adapter.encode(&scene).unwrap();

    let t_scalar = Instant::now();
    let updated = snapshot
        .with_scalar_author_body(&edited_bytes, 2, true, limits)
        .unwrap();
    let scalar_ms = t_scalar.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(updated.author_revision, 2);

    // Compare legacy F1 v1 full-body delta vs new F1 v2 sparse patch delta.
    let v1_delta_bytes = encoded_pretty.len() + edited_bytes.len();
    let v1_history_100_mib = (v1_delta_bytes as f64 * 100.0) / (1024.0 * 1024.0);

    use cell_project::ProjectDomainAdapter;
    use cell_semantics::{SemanticActionRequest, SemanticValue};
    let working = adapter
        .open_working_state(asset, &encoded_pretty)
        .unwrap()
        .unwrap();
    let move_req = SemanticActionRequest {
        request_id: ids.generate(),
        target: scene_editor::entity_ref(asset, first_entity),
        operation: "scene.transform_set".parse().unwrap(),
        arguments: [
            ("scene.translation_x", 42.0),
            ("scene.translation_y", 1.0),
            ("scene.translation_z", -3.0),
            ("scene.rotation_x", 0.0),
            ("scene.rotation_y", 0.0),
            ("scene.rotation_z", 0.0),
            ("scene.rotation_w", 1.0),
            ("scene.scale_x", 1.0),
            ("scene.scale_y", 1.0),
            ("scene.scale_z", 1.0),
        ]
        .into_iter()
        .map(|(k, v)| (k.parse().unwrap(), SemanticValue::Number(v)))
        .collect(),
        expected_revision: Some(0),
        dry_run: false,
    };
    let t_v2 = Instant::now();
    let prepared = working.prepare_action(asset, 0, &move_req).unwrap().unwrap();
    let v2_prepare_ms = t_v2.elapsed().as_secs_f64() * 1000.0;
    let v2_delta_bytes = serde_json::to_vec(&prepared.delta).unwrap().len();
    let v2_history_100_kib = (v2_delta_bytes as f64 * 100.0) / 1024.0;
    let t_apply = Instant::now();
    let next_working = working.transition(&prepared.delta, false).unwrap();
    let v2_transition_ms = t_apply.elapsed().as_secs_f64() * 1000.0;
    let reverted = next_working.transition(&prepared.delta, true).unwrap();
    assert_eq!(reverted.encode(), encoded_pretty);

    println!(
        "[baseline entities={entity_count}] pretty_json={:.2} MiB | project_static={:.2} ms | with_scalar_author_body={:.2} ms | v1_delta={:.2} MiB (100steps={:.1} MiB) | v2_sparse_delta={} B (100steps={:.1} KiB) | v2_prepare={:.2} ms | v2_transition={:.2} ms",
        encoded_pretty.len() as f64 / (1024.0 * 1024.0),
        proj_ms,
        scalar_ms,
        v1_delta_bytes as f64 / (1024.0 * 1024.0),
        v1_history_100_mib,
        v2_delta_bytes,
        v2_history_100_kib,
        v2_prepare_ms,
        v2_transition_ms,
    );
}

#[test]
#[ignore = "Phase 0 scale baseline measurement"]
fn phase0_scene_scale_baseline_1k_and_10k() {
    measure_scale(1_000);
    measure_scale(10_000);
}
