#[path = "../../blueprint/tests/support/library_error_mode_embedded.rs"]
mod common;
use blueprint_editor::{BehaviorAttachment, EmbeddedBehavior};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::sync::Arc;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
async fn exercise() {
    let mut ids = SequenceIdGenerator::new(732_000_000);
    let asset = ids.generate();
    let (definition, node) = common::definition(&mut ids);
    let adapter = ui_editor::UiProjectAdapter::new();
    let mut document = adapter
        .decode_layout(
            &cell_project::ProjectDomainAdapter::create_document(&adapter, asset).unwrap(),
        )
        .unwrap();
    document.attachment = Some(BehaviorAttachment::from_inline(
        ids.generate(),
        EmbeddedBehavior {
            definition,
            slot: Default::default(),
        },
    ));
    let bytes = adapter.encode_layout(&document).unwrap();
    common::exercise(
        asset,
        db::AssetKind::Custom("ui".into()),
        bytes,
        Arc::new(adapter),
        "/attachment/source/definition",
        node,
    )
    .await;
}
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn real_ui_library_error_mode_mutation_and_verified_noop() {
    pollster::block_on(exercise());
}
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen_test::wasm_bindgen_test]
async fn real_ui_library_error_mode_mutation_and_verified_noop() {
    exercise().await;
}
