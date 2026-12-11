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
    let encoded_compact = serde_json::to_vec(&scene).unwrap();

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

    // Current F1 SpatialDelta stores full canonical before + after JSON per step.
    let spatial_delta_bytes = encoded_pretty.len() + edited_bytes.len();
    let history_100_mib = (spatial_delta_bytes as f64 * 100.0) / (1024.0 * 1024.0);
    let exceeds_4mib_single_delta = spatial_delta_bytes > 4 * 1024 * 1024;

    println!(
        "[baseline entities={entity_count}] pretty_json={:.2} MiB ({} B) | compact_json={:.2} MiB | project_static={:.2} ms | with_scalar_author_body={:.2} ms | spatial_delta_1step={:.2} MiB (exceeds_4MiB={}) | spatial_100steps={:.1} MiB",
        encoded_pretty.len() as f64 / (1024.0 * 1024.0),
        encoded_pretty.len(),
        encoded_compact.len() as f64 / (1024.0 * 1024.0),
        proj_ms,
        scalar_ms,
        spatial_delta_bytes as f64 / (1024.0 * 1024.0),
        exceeds_4mib_single_delta,
        history_100_mib,
    );
}

#[test]
#[ignore = "Phase 0 scale baseline measurement"]
fn phase0_scene_scale_baseline_1k_and_10k() {
    measure_scale(1_000);
    measure_scale(10_000);
}
