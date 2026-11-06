//! Factory-only contract: no Provider, Storage, writer lease or project IO.
use blueprint_editor::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{ProjectCreationTemplate, ProjectDomainAdapter, ProjectTemplateAsset};
use std::sync::Mutex;
#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);
static WINDOW: Mutex<()> = Mutex::new(());
#[path = "support/format_environment.rs"]
mod format_environment;
fn spec(path: &str, name: &str) -> ProjectTemplateAsset {
    ProjectTemplateAsset {
        kind: db::AssetKind::Blueprint,
        path: db::AssetPath::new(path).unwrap(),
        display_name: name.into(),
    }
}
fn id(seed: u128) -> db::AssetId {
    SequenceIdGenerator::new(seed).generate()
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn trusted_metadata_and_core_owner_namespaces_produce_real_canonical_programs() {
    let _guard = WINDOW.lock().unwrap();
    let factory = BlueprintCreationTemplate::new(
        "trusted.bp-two-owner.v1",
        vec![
            spec("Graphs/First.bp", "First visible name"),
            spec("Other/Second.bp", "Second visible name"),
        ],
    )
    .unwrap();
    assert_eq!(factory.profile_id(), "trusted.bp-two-owner.v1");
    let metadata = factory.asset_specs();
    assert_eq!(metadata[0].path.as_str(), "Graphs/First.bp");
    assert_eq!(metadata[1].display_name, "Second visible name");
    let mut detached = factory.asset_specs();
    detached[0].display_name = "not current metadata".into();
    assert_eq!(factory.asset_specs()[0].display_name, "First visible name");
    let a = id(841_000_000);
    let b = id(842_000_000);
    let adapter = format_environment::prepared_adapter();
    let first = factory.create_document(0, a).unwrap();
    let second = factory.create_document(1, b).unwrap();
    assert_ne!(first, second);
    assert_eq!(first, adapter.create_document(a).unwrap());
    assert_eq!(second, adapter.create_document(b).unwrap());
    // Asset identity, not the spec index, controls the actual body namespace.
    assert_eq!(factory.create_document(0, b).unwrap(), second);
    assert_eq!(factory.create_document(1, a).unwrap(), first);
    let da = decode_program(&first).unwrap();
    let db = decode_program(&second).unwrap();
    assert_eq!(encode_program(&da).unwrap(), first);
    assert_eq!(encode_program(&db).unwrap(), second);
    assert_eq!(
        (da.schema_id.as_str(), da.schema_version),
        ("cell.blueprint_program", 1)
    );
    let aa = da.attachment.inline_definition().unwrap();
    let bb = db.attachment.inline_definition().unwrap();
    assert_ne!(aa.id, bb.id);
    assert_ne!(da.main_graph, db.main_graph);
    for (doc, definition) in [(&da, aa), (&db, bb)] {
        doc.validate().unwrap();
        let graph = definition.graph(doc.main_graph).unwrap();
        assert_eq!(graph.nodes.len(), 1);
        assert_eq!(graph.nodes[0].template, NodeTemplate::BeginPlay);
        assert!(graph.connections.is_empty());
        assert!(graph.presentation.groups.is_empty());
        assert_eq!(definition.events.len(), 1);
        assert_eq!(definition.handlers.len(), 1);
    }
    assert_ne!(
        aa.graph(da.main_graph).unwrap().nodes[0].id,
        bb.graph(db.main_graph).unwrap().nodes[0].id,
        "never copy A's persistent IDs into B"
    );
    let domains = factory.domain_adapters();
    assert_eq!(domains.len(), 1);
    assert!(domains[0].supports(&db::AssetKind::Blueprint));
    let d = domains[0].persistence_descriptor().unwrap();
    assert_eq!(
        (d.canonical_codec, d.canonical_version, d.working_schema),
        (
            "cell.blueprint_program",
            1,
            "cell.blueprint.program-working.v1"
        )
    );
    assert_eq!(
        d.operations,
        adapter.persistence_descriptor().unwrap().operations
    );
    assert!(d.operations.contains(&"blueprint.nodes_move"));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn invalid_configuration_and_index_fail_before_any_body_codec() {
    let _guard = WINDOW.lock().unwrap();
    let capture = BlueprintCodecWorkCapture::start();
    const LONG: &str = concat!(
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "a"
    );
    for profile in [
        "",
        " leading",
        "trailing ",
        "bad/profile",
        "nonascii.汉",
        LONG,
    ] {
        assert!(BlueprintCreationTemplate::new(profile, vec![spec("Graph.bp", "Graph")]).is_err());
    }
    assert!(BlueprintCreationTemplate::new("valid.v1", vec![]).is_err());
    let mut wrong = spec("Wrong.bp", "Wrong kind");
    wrong.kind = db::AssetKind::Scene;
    assert!(BlueprintCreationTemplate::new("valid.v1", vec![wrong]).is_err());
    for title in [
        "".to_string(),
        "  \t".into(),
        "control\nlabel".into(),
        "x".repeat(256),
    ] {
        let mut s = spec("Graph.bp", "temporary");
        s.display_name = title;
        assert!(BlueprintCreationTemplate::new("valid.v1", vec![s]).is_err());
    }
    assert!(
        BlueprintCreationTemplate::new(
            "valid.v1",
            vec![spec("Same.bp", "First"), spec("Same.bp", "Second")]
        )
        .is_err()
    );
    assert!(
        BlueprintCreationTemplate::new(
            "valid.v1",
            vec![
                spec("Graph.bp", "Parent file"),
                spec("Graph.bp/Child.bp", "Child")
            ]
        )
        .is_err()
    );
    // A lexicographically interleaved unrelated file cannot hide prefix conflicts.
    assert!(
        BlueprintCreationTemplate::new(
            "valid.v1",
            vec![
                spec("A", "Parent file"),
                spec("A!", "Other"),
                spec("A/Child.bp", "Child")
            ]
        )
        .is_err()
    );
    assert!(db::AssetPath::new("../bad.bp").is_err());
    let f = BlueprintCreationTemplate::new("valid.v1", vec![spec("Graph.bp", "Graph")]).unwrap();
    assert!(f.create_document(1, id(843_000_000)).is_err());
    assert!(f.create_document(usize::MAX, id(843_000_000)).is_err());
    let s = capture.snapshot();
    capture.stop();
    assert_eq!(s.document_decodes, 0);
    assert_eq!(s.document_encodes, 0);
    assert_eq!(s.typed_decode_attempts, 0);
    assert_eq!(s.typed_encode_attempts, 0);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn factory_has_no_forced_ab_count_or_profile_normalization() {
    let _guard = WINDOW.lock().unwrap();
    let f = BlueprintCreationTemplate::new(
        "Host.Single_1",
        vec![spec("Custom/Only.bp", "  exact visible name  ")],
    )
    .unwrap();
    assert_eq!(f.profile_id(), "Host.Single_1");
    assert_eq!(f.asset_specs()[0].display_name, "  exact visible name  ");
    let f = BlueprintCreationTemplate::new(
        "Host.Three_1",
        vec![
            spec("One.bp", "1"),
            spec("Two.bp", "2"),
            spec("Three.bp", "3"),
        ],
    )
    .unwrap();
    assert_eq!(f.asset_specs().len(), 3);
    assert!(f.create_document(2, id(844_000_000)).is_ok());
    // This is factory configurability only. Core's initial supported owner count
    // and aggregate creation budgets are enforced at the actual create boundary.
}
