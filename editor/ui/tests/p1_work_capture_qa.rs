//! One test owns these process-global observation epochs; default test parallelism cannot contaminate them.
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::ProjectDomainAdapter;
use std::sync::Arc;
#[test]
fn work_observation_is_default_off_cross_thread_and_replacement_isolated() {
    assert!(!blueprint_definition::work_observation::definition_work_observation_enabled());
    let mut ids = SequenceIdGenerator::new(983_500_000);
    let asset: db::AssetId = ids.generate();
    let definition =
        blueprint_editor::behavior::deterministic_initial_behavior::<(), ()>(*asset.as_raw())
            .definition;
    let definition = Arc::new(definition);
    let first = blueprint_definition::DefinitionWorkCapture::start();
    let on_worker = definition.clone();
    std::thread::spawn(move || {
        let _full = on_worker.as_ref().clone();
        assert!(
            on_worker
                .validate(blueprint_definition::DefinitionLimits {
                    graphs: 0,
                    ..Default::default()
                })
                .is_err()
        );
    })
    .join()
    .unwrap();
    assert_eq!(first.snapshot().full_clone_calls, 1);
    assert_eq!(first.snapshot().full_validate_calls, 1);
    let second = blueprint_definition::DefinitionWorkCapture::start();
    first.stop();
    let _ = definition.as_ref().clone();
    assert_ne!(first.snapshot().capture_id, second.snapshot().capture_id);
    assert_eq!(first.snapshot().full_clone_calls, 1);
    assert_eq!(second.snapshot().full_clone_calls, 1);
    second.stop();
    let _ = definition.as_ref().clone();
    assert_eq!(second.snapshot().full_clone_calls, 1);
    assert!(!blueprint_definition::work_observation::definition_work_observation_enabled());
    let ui = ui_editor::owning_working::UiAuthorWorkCapture::start();
    std::thread::spawn(move || {
        let adapter = ui_editor::UiProjectAdapter::new();
        let bytes = adapter.create_layout_document(asset).unwrap();
        let doc = adapter.decode_layout(&bytes).unwrap();
        let _ = doc.clone();
    })
    .join()
    .unwrap();
    let observed = ui.snapshot();
    assert!(observed.work.full_decodes > 0);
    assert!(observed.work.full_encodes > 0);
    assert!(observed.work.full_layout_clones > 0);
    let ui2 = ui_editor::owning_working::UiAuthorWorkCapture::start();
    ui.stop();
    let adapter = ui_editor::UiProjectAdapter::new();
    let bytes = adapter.create_layout_document(asset).unwrap();
    let _ = adapter.decode_layout(&bytes).unwrap();
    assert_eq!(ui.snapshot(), observed);
    assert!(ui2.snapshot().work.full_decodes > 0);
    ui2.stop();
    let codec = blueprint_editor::BlueprintCodecWorkCapture::start();
    std::thread::spawn(move || {
        let adapter = blueprint_editor::BlueprintProjectAdapter::new();
        let bytes = adapter.create_document(asset).unwrap();
        let _ = adapter.open_working_state(asset, &bytes).unwrap();
    })
    .join()
    .unwrap();
    let old = codec.snapshot();
    assert!(old.document_encodes + old.typed_encode_attempts > 0);
    assert!(old.document_decodes + old.typed_decode_attempts > 0);
    let codec2 = blueprint_editor::BlueprintCodecWorkCapture::start();
    codec.stop();
    let adapter = blueprint_editor::BlueprintProjectAdapter::new();
    let _ = adapter.create_document(asset).unwrap();
    assert_eq!(codec.snapshot(), old);
    assert!(codec2.snapshot().document_encodes + codec2.snapshot().typed_encode_attempts > 0);
    codec2.stop();
}
