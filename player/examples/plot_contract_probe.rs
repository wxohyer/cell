//! QA-only report of the actual SDK registration; no Plot production execution.
fn main() {
    let library = cell_player::functions::builtin::plot_types::registered();
    let spec = library.spec();
    let digest = cell_blueprint_function::library_type_contract_digest(spec)
        .expect("actual SDK Plot type contract must validate");
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "library": spec.id,
            "types": spec.types,
            "library_type_contract_digest": digest,
            "core_expected_digest": blueprint::plot_protocol::TYPE_DIGEST,
            "digest_matches": digest == blueprint::plot_protocol::TYPE_DIGEST,
        }))
        .unwrap()
    );
    assert_eq!(
        digest,
        blueprint::plot_protocol::TYPE_DIGEST,
        "Core nominal Host contract must equal the actual SDK registration"
    );
}
