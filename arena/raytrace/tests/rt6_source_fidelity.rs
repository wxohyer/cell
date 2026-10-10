//! Strict source/migration boundaries. These are CPU imports and serialized
//! artifact qualification; they do not request a GPU or claim GPU replay.
#![cfg(not(target_arch = "wasm32"))]
use raytrace::{cpu_budget::CpuBudget, snapshot::RenderJobSnapshot};

#[test]
fn actual_gpu20_producer_snapshots_are_rejected_without_rewrite_or_budget_leak() {
    let budget = CpuBudget::new(16 * 1024 * 1024);
    for bytes in [
        &include_bytes!("fixtures/rt6/gpu20-materials-compact4-v2.json")[..],
        &include_bytes!("fixtures/rt6/gpu20-materials-extended8-v2.json")[..],
    ] {
        let original = bytes.to_vec();
        let before = budget.stats().unwrap().used;
        let error = match RenderJobSnapshot::decode(bytes, &budget, &|| false) {
            Ok(_) => panic!("GPU20 original producer snapshot must not replay under GPU30"),
            Err(error) => error,
        };
        assert!(error.contains("renderer/shader/input profile"), "{error}");
        assert_eq!(bytes, original);
        assert_eq!(budget.stats().unwrap().used, before);
    }
}
#[test]
fn unresized_specular_png16_reaches_the_formal_precision_rejection() {
    for bytes in [
        &include_bytes!("fixtures/rt6/specularTexture-png16-original.glb")[..],
        &include_bytes!("fixtures/rt6/specularColorTexture-png16-original.glb")[..],
    ] {
        let original = bytes.to_vec();
        let error = pollster::block_on(raytrace::adapters::import_glb(bytes)).unwrap_err();
        assert!(
            error.contains("16-bit or HDR images require an explicit precision conversion policy"),
            "{error}"
        );
        assert_eq!(bytes, original);
    }
}
