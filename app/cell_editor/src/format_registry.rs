//! The published Cell baseline inventory shares one checked source with documentation.
pub(crate) fn current_inventory() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../../../docs/architecture/format-baseline-registry.json"
    ))
    .expect("checked Cell format registry")
}
