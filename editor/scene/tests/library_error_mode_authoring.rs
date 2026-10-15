#[path = "../../blueprint/tests/support/library_error_mode_embedded.rs"]
mod common;
use blueprint_editor::{BehaviorAttachment, EmbeddedBehavior};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::sync::Arc;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
async fn exercise(prefab: bool) {
    let mut ids = SequenceIdGenerator::new(733_000_000);
    let asset = ids.generate();
    let (definition, node) = common::definition(&mut ids);
    let attachment = Some(BehaviorAttachment::from_inline(
        ids.generate(),
        EmbeddedBehavior {
            definition,
            slot: Default::default(),
        },
    ));
    if prefab {
        let mut document = cell_3d::document::PrefabDocument::new(asset, "Actual embedded task");
        document.scene.attachment = attachment;
        let adapter = scene_editor::PrefabProjectAdapter::new();
        common::exercise(
            asset,
            db::AssetKind::Prefab,
            adapter.encode(&document).unwrap(),
            Arc::new(adapter),
            "/scene/attachment/source/definition",
            node,
        )
        .await;
    } else {
        let mut document = cell_3d::document::SceneDocument::new("Actual embedded task");
        document.attachment = attachment;
        let adapter = scene_editor::SceneProjectAdapter::new();
        common::exercise(
            asset,
            db::AssetKind::Scene,
            adapter.encode(&document).unwrap(),
            Arc::new(adapter),
            "/attachment/source/definition",
            node,
        )
        .await;
    }
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn real_scene_library_error_mode_mutation_and_verified_noop() {
    pollster::block_on(exercise(false));
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn real_scene_library_error_mode_mutation_and_verified_noop() {
    exercise(false).await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn real_prefab_library_error_mode_mutation_and_verified_noop() {
    pollster::block_on(exercise(true));
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn real_prefab_library_error_mode_mutation_and_verified_noop() {
    exercise(true).await;
}
